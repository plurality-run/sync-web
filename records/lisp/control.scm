(macro (config root standard map-source chain ledger federation routes authorization operation)
  ;; Install ordinary functions in the handler scope, with request-local nodes.
  (define operations
    '(
  (define (evaluate! . options)
    (~evaluate #f options))

  (define (manage! . options)
    ;; The Journal boundary dispatches here only for a directly authenticated owner.
    (let* ((fields (~named-fields options '(:operation :operations)))
           (commands (if (assq :operation fields) (list (cadar fields))
                         (and (pair? fields) (cadar fields)))))
      (if (not (and (= (length fields) 1) (proper-list? commands)))
          (error 'control-query-error "Supply exactly one of :operation and :operations"))
      (set! ledger-node (~finish-management ledger-node commands))
      #t))

  (define (execute! . options)
    (let ((fields (~named-fields options '(:program)))
          (before-ledger ledger-node)
          (before-hooks hooks-node))
      (if (null? fields) (error 'control-query-error "Missing :program"))
      (catch #t
        (lambda () (~execute-program (cadar fields) ~dispatch-owner))
        (lambda error-args
          (set! ledger-node before-ledger)
          (set! hooks-node before-hooks)
          (apply throw error-args)))))

  (define (~dispatch-owner method options)
    (apply (case method
             ((evaluate!) evaluate!) ((manage!) manage!) ((execute!) execute!) ((configure!) configure!))
           options))

  (define (configure! . options)
    (let* ((fields (~named-fields options '(:path :value)))
           (path (assq :path fields))
           (value (assq :value fields)))
      (if (not path) (error 'control-query-error "Missing :path"))
      (~configure-hook! (cadr path) (and value (cadr value)) (and value #t))))

  (define* (~owner-request request verifier (outer-evaluate #f) (owner-configure #f)
                                 (continuation? #f) (stage-head #f) (outbound #f) (recall-remote #f) (resume-owner #f))
    ;; Only the trusted Root query handler may supply the private owner verifier.
    (let* ((fields (~envelope-fields request '(function arguments authentication)))
           (function (assq 'function fields))
           (arguments (assq 'arguments fields))
           (authentication (assq 'authentication fields)))
      (if (not authentication)
          (error 'authentication-error "Owner authentication required"))
      (let* ((credentials (~envelope-fields (cadr authentication) '(credentials)))
             (credential (assq 'credentials credentials)))
        (if (not (and credential
                      (equal? (sync-hash (expression->byte-vector (cadr credential))) verifier)))
            (error 'authentication-error "Owner authentication failed")))
      (if (not (and function (memq (cadr function) '(evaluate! evaluate-inner! manage! execute! configure! stage-bridge-head-inner!))))
          (error 'control-query-error "Unknown Control function"))
      (let ((options (~method-arguments
                      (~envelope-fields (if arguments (cadr arguments) '()) #f))))
        (case (cadr function)
          ((evaluate!)
           (let ((route (assq :route (~named-fields options '(:query :route :step)))))
             (if (and outer-evaluate (not (and route (not (null? (cadr route))))))
                 (list (outer-evaluate) #f)
                 (~evaluate #f options #t outbound recall-remote resume-owner))))
          ((evaluate-inner!)
           (unless continuation? (error 'authentication-error "Control continuation authentication failed"))
           (list (~evaluate #f options #t #f recall-remote resume-owner) #f))
          ((stage-bridge-head-inner!)
           (unless (and continuation? stage-head)
             (error 'authentication-error "Control continuation authentication failed"))
           (list (stage-head options) #f))
          ((configure!) (list (if owner-configure (owner-configure options)
                                  (apply configure! options)) #f))
          (else (list (~dispatch-owner (cadr function) options) #f))))))

  (define (~envelope-fields fields allowed)
    (if (not (proper-list? fields))
        (error 'control-query-error "Expected a list of named fields"))
    (let validate ((remaining fields) (seen '()))
      (if (null? remaining) fields
          (let ((field (car remaining)))
            (if (not (and (pair? field) (pair? (cdr field)) (null? (cddr field))
                          (symbol? (car field)) (not (memq (car field) seen))
                          (or (not allowed) (memq (car field) allowed))))
                (error 'control-query-error "Invalid or repeated named field"))
            (validate (cdr remaining) (cons (car field) seen))))))

  (define* (~publish! public-key sign (sign-handoff #f) (federation-public-key #f))
    ;; Only trusted Root stepping supplies the transient signer.
    (let* ((ledger (sync-eval ledger-node))
           (index (catch 'index-error
                    (lambda () (+ 1 (cadr (assq 'latest-published-index
                                               ((ledger 'recall) #f -1 #f #f #f :metadata 'coordinates)))))
                    (lambda args 0))))
      (~ledger-hook 'ledger-step-preparation ledger (list index))
      (let ((published ((ledger 'step!) public-key sign
                        (and (positive? index) sign-handoff) federation-public-key)))
        (unless (= published index)
          (error 'integrity-error "Prepared step differs from published step"))
        (set! ledger-node (ledger))
        published)))

  (define (~bridge-established? endpoint)
    (((sync-eval federation-node) '~bridge-established?) (sync-eval ledger-node) endpoint))

  (define (~acquire-bridge-head codec endpoint exchange)
    (((sync-eval federation-node) '~acquire-bridge-head) (sync-eval ledger-node) codec endpoint exchange))

  (define (~acquire-first-bridge-head codec endpoint direction read)
    (((sync-eval federation-node) '~acquire-first-bridge-head) (sync-eval ledger-node) codec endpoint direction read))

  (define* (~stage-bridge-head! codec endpoint wire (direction #f))
    (let* ((ledger (sync-eval ledger-node))
           (federation (sync-eval federation-node))
           (result ((federation 'stage-head!) ledger endpoint direction ((federation '~decode-offer) codec wire))))
      (set! ledger-node (ledger))
      result))

  (define* (~evaluate working-route options (report? #f) (outbound #f) (recall-remote #f) (resume-owner #f))
    (let* ((fields (~named-fields options '(:query :route :step)))
           (query (assq :query fields))
           (route (assq :route fields))
           (step (assq :step fields)))
      (if (or (not query) (and step (not (integer? (cadr step)))))
          (error 'control-query-error "Expected :query and an optional integer :step"))
      (let* ((remote (and route (not (null? (cadr route)))))
             (step (if step (cadr step) -1)))
        (if remote
            (begin
              (~query-plan (cadr query) #t #t)
              (unless (and outbound (not working-route))
                (error 'federation-unimplemented "Outbound evaluation requires the trusted dispatcher"))
              (let* ((working (~outbound-working-route (sync-eval ledger-node) (cadr route)))
                     (result (outbound working (cadr query) step)))
                (if report? (list result #f) result)))
            (let* ((candidate (sync-eval ledger-node))
                   (prepared (~prepare-with-recall candidate
                              (and working-route (list working-route (~working-principal candidate working-route)))
                              (cadr query) step recall-remote))
                   (report (if (and resume-owner (pair? (cadddr prepared)))
                               (resume-owner (cddr prepared))
                               (~commit-operation candidate prepared))))
              (if report? report (car report)))))))

  (define (~commit-operation candidate prepared)
    (let ((report (~apply-operation! candidate prepared)))
      (set! ledger-node (candidate))
      report))

  (define (~journal-hook name dispatch arguments)
    (let ((hook (~configure-hook! (list 'hooks name) #f #f)))
      (when hook
        (~execute-program hook dispatch arguments))))

  (define (~evaluation-report? report)
    (and (proper-list? report) (= (length report) 2) (boolean? (cadr report))))

  (define (~complete-evaluation report operation dispatch)
    (if (not (~evaluation-report? report)) report
        (begin
          (when (cadr report)
            (catch #t
              (lambda () (~journal-hook 'journal-evaluate-mutation dispatch (list operation (car report))))
              (lambda args #f)))
          (car report))))

  (define* (~execute-program program dispatch (arguments '()))
    ;; Only the trusted application dispatcher carries the original owner authority.
    (if (not (and (pair? program) (eq? (car program) 'lambda) (pair? (cdr program)) (pair? (cddr program))))
        (error 'control-query-error "Expected a supplied program lambda"))
    (if (not (~program-value? program #t))
        (error 'control-query-error "Program must contain only inert data"))
    (let ((journal
            (lambda (method)
              (if (not (memq method '(evaluate! manage! execute! configure!)))
                  (error 'authorization-error "Not an application-facing Control operation: ~S" method))
              (lambda options
                (if (not (~program-value? options #t))
                    (error 'control-query-error "Journal arguments cannot contain evaluator capabilities"))
                (when (and (eq? method 'configure!)
                           (member (assoc :path (~named-fields options '(:path :value)))
                                   '((:path (private control administrator-secret))
                                     (:path (private control continuation-secret))
                                     (:path (private control federation-key))
                                     (:path (private control federation-pending)))))
                  (error 'authorization-error "Private Control credential is not a program setting"))
                (dispatch method options)))))
      (let ((result (apply (~masked-lambda program) (cons journal arguments))))
        (if (not (~program-value? result))
            (error 'control-query-error "Program result cannot contain evaluator capabilities"))
        result)))

  (define (~masked-lambda program)
    (let ((environment (inlet)) (root-environment (rootlet)))
      (for-each (lambda (binding)
                  (catch #t (lambda () (varlet environment (car binding) '*removed*)) (lambda args #f)))
                root-environment)
      (for-each (lambda (name) (varlet environment name (root-environment name)))
                '(* + - / < <= = > >= and append apply assq assoc begin boolean? byte-vector?
                  caar cadr caddr car case catch cddr cdr cond cons define else eq? equal? error
                  for-each if integer? keyword? lambda length let let* letrec list list? map member memq
                  not null? number? or pair? quasiquote quote reverse set! string? symbol? unquote
                  unquote-splicing vector vector? vector-length vector-ref zero?))
      (coverlet environment)
      (eval (byte-vector->expression (expression->byte-vector program)) environment)))

  (define (~configure-hook! path value supplied?)
    (if (not (and (list? path) (= (length path) 2) (eq? (car path) 'hooks)
                  (memq (cadr path) '(ledger-call-mutation journal-evaluate-mutation
                                     ledger-step-preparation journal-step-publication))))
        (error 'configuration-error "Unknown hook setting: ~S" path))
    (let* ((hooks (byte-vector->expression hooks-node))
           (name (cadr path))
           (existing (assq name hooks)))
      (if (not supplied?)
          (and existing (cadr existing))
          (begin
            (if (not (or (eq? value #f)
                         (and (list? value) (>= (length value) 3) (eq? (car value) 'lambda))))
                (error 'configuration-error "A hook must be one lambda or #f"))
            (let ((rest (let remove ((entries hooks))
                          (cond ((null? entries) '())
                                ((eq? name (caar entries)) (cdr entries))
                                (else (cons (car entries) (remove (cdr entries))))))))
              (set! hooks-node (expression->byte-vector (if value (cons (list name value) rest) rest))))
            #t))))

  (define (~ledger-hook name ledger arguments)
    (let ((hook (~configure-hook! (list 'hooks name) #f #f)))
      (when hook
        (let ((capability (lambda (method)
                            (if (not (memq method '(call! create! delete! copy! rewind!)))
                                (error 'authorization-error "Not a local mutation hook operation: ~S" method))
                            (ledger method))))
          (apply (~masked-lambda hook) (cons capability arguments))))))

  (define (~outbound-working-route ledger route)
    (~indexed-outbound-route ledger route '()))

  (define* (~indexed-outbound-route ledger route steps (ceiling #f))
    (if (symbol? route)
        (or ((ledger 'recall) #f -1 (expression->byte-vector 'context)
             (expression->byte-vector 'routes) -1 'route (list route steps) :ceiling ceiling)
            (error 'route-error "No published route for principal: ~S" route))
        (begin
          (unless (and (pair? route) (proper-list? route))
            (error 'route-error "Expected a principal or an ordered endpoint route"))
          (unless (<= (length steps) (+ (length route) 1))
            (error 'route-error "Too many route steps"))
          (let index ((rest route) (steps steps))
            (cons (if (null? steps) -1 (car steps))
                  (if (null? rest) '()
                      (begin
                        (unless (string? (car rest)) (error 'route-error "Expected an endpoint URL"))
                        (cons (car rest) (index (cdr rest) (if (null? steps) '() (cdr steps)))))))))))

  (define (~working-principal ledger working-route)
    ((ledger 'call!) (expression->byte-vector 'context) (expression->byte-vector 'routes)
     'principal (list working-route)))

  (define (~require-working-principal ledger working-route original)
    ;; Re-entry must not substitute the current occupant of a reassigned route.
    (unless (and (symbol? original)
                 (eq? original (~working-principal ledger working-route)))
      (error 'authorization-error "Federated route no longer identifies the original principal"))
    original)

  (define (~serve-recall-proof working-route original anchor step namespace resource state method arguments)
    ;; Serve one resolved read from the witnessed view, under current grants.
    (unless (and (integer? step) (>= step 0) (integer? state)
                 (symbol? namespace) (symbol? resource) (symbol? method))
      (error 'control-query-error "Expected concrete recall coordinates"))
    (let* ((ledger (sync-eval ledger-node))
           (ns (expression->byte-vector namespace))
           (name (expression->byte-vector resource))
           (prefix? (pair? anchor))
           (ceiling (and prefix? (car anchor)))
           (base (and (not prefix?) anchor))
           (proof-mode (if prefix? 'prefix #t)))
      (~require-working-principal ledger working-route original)
      (let* ((head (if prefix?
                       (let ((proof ((ledger 'recall) #f step #f #f #f :metadata 'coordinates
                                     :ceiling ceiling :proof? 'prefix)))
                         (unless (equal? (sync-digest (car proof)) (cadr anchor))
                           (error 'integrity-error "Recall proof does not match the selected historical head"))
                         (cadr proof))
                       ((ledger 'recall) base step #f #f #f :metadata 'coordinates)))
             (coordinates ((ledger 'recall) base step ns name state :metadata 'coordinates :ceiling ceiling))
             (selected-state (cadr (assq 'state coordinates))))
        (unless (~authorized? ledger working-route namespace
                 (list 'recall :resource resource :method method :arguments arguments
                       :route '() :steps (list step) :heads (cdr (assq 'latest-published-index head))
                       :state selected-state :state-head (cadr (assq 'state-head coordinates))))
          (error 'authorization-error "Historical operation is not authorized"))
        (car ((ledger 'recall) base step ns name selected-state method
              (~method-arguments arguments) :ceiling ceiling :proof? proof-mode)))))

  (define* (~prepare-signed-evaluation codec working-route
                                             sender-anchor sender-step key-proof
                                             terminal-anchor terminal-step route-proof
                                             body signature decode-query (recall-remote #f))
    (let ((verified (~verify-invocation 'verify-evaluation working-route sender-anchor sender-step key-proof
                      terminal-anchor terminal-step route-proof body signature)))
      (apply ~prepare-federated codec working-route (car verified)
             (append (decode-query (cadr verified)) (if recall-remote (list recall-remote) '())))))

  (define (~serve-signed-recall working-route sender-anchor sender-step key-proof
                                terminal-anchor terminal-step route-proof read-anchor body signature decode-read)
    (let ((verified (~verify-invocation 'verify-recall working-route sender-anchor sender-step key-proof
                      terminal-anchor terminal-step route-proof body signature)))
      (apply ~serve-recall-proof working-route (car verified) read-anchor (decode-read (cadr verified)))))

  (define (~verify-invocation method working-route sender-anchor sender-step key-proof
                               terminal-anchor terminal-step route-proof body signature)
    (((sync-eval federation-node) method) (sync-eval ledger-node)
     (list sender-anchor sender-step key-proof)
     (list terminal-anchor terminal-step working-route route-proof) body signature))

  (define (~finish-management ledger commands)
    (let continue ((work (~stage-management! ledger commands)))
      (case (car work)
        ((managed) (cadr work))
        ((need-route)
         (let ((resolved (((sync-eval federation-node) 'traverse-route)
                          (caddr work) #f #f (cadddr work))))
           (continue (~resume-operation (cadr work) (list 'route-ready (cadr resolved)))))))))

  (define (~prepare-with-recall ledger caller query step resolver)
    (let advance ((work (~prepare-operation ledger caller query step)))
      (case (car work)
        ((prepared) (cadr work))
        ((need-recall)
         (unless resolver (error 'federation-unimplemented "Remote recall requires the trusted dispatcher"))
         (advance (~resume-operation (cadr work) (resolver ledger (caddr work) (cadddr work))))))))

  (define* (~prepare-federated codec working-route original query (step -1) (recall-remote #f))
    (let ((prepared (~prepare-with-recall (sync-eval ledger-node) (list working-route original)
                     query step recall-remote)))
      (list working-route original (cadr prepared) (~encode-prepared codec (caddr prepared)))))

  (define (~resume-prepared-federated! codec working-route original reads prepared)
    (~commit-operation (sync-eval ledger-node)
     (list (list working-route original) reads (~decode-prepared codec prepared) '())))

  (define* (~authorized? ledger working-route namespace operation (partial? #f))
    (or (not working-route)
        (and (eq? namespace 'content)
             (catch 'resource-error
               (lambda ()
                 (let* ((context (expression->byte-vector 'context))
                        (principal (~working-principal ledger working-route)))
                   (and (symbol? principal)
                        ((ledger 'call!) context (expression->byte-vector 'authorization)
                         (if partial? 'recall-possible? 'authorized?) (list principal operation)))))
               (lambda args #f)))))

  (define (~recorded-arguments arguments)
    ;; Ledger records supplied keyword/value pairs, not inserted defaults.
    (let loop ((tail arguments))
      (cond ((null? tail) '())
            ((and (pair? (cdr tail)) (keyword? (car tail)))
             (cons (list (keyword->symbol (car tail)) (cadr tail)) (loop (cddr tail))))
            (else (error 'authorization-error "Replay does not carry named arguments")))))

  (define (~method-arguments arguments)
    (apply append (map (lambda (entry) (list (symbol->keyword (car entry)) (cadr entry))) arguments)))

  (define (~named-fields options allowed)
    ;; Preserve caller order and the difference between omission and a supplied #f.
    (let loop ((options options) (fields '()))
      (cond ((null? options) (reverse fields))
            ((not (and (pair? options) (pair? (cdr options))
                       (memq (car options) allowed) (not (assq (car options) fields))))
             (error 'control-query-error "Invalid, repeated, or missing named argument"))
            (else (loop (cddr options) (cons (list (car options) (cadr options)) fields))))))

  (define (publish-with-federation root ledger-key sign handoff)
       (let* ((pending ((root 'get) '(private control federation-pending)))
              (key (or pending ((root 'get) '(private control federation-key))))
              (step (~publish! ledger-key sign handoff (car key))))
         (when pending
           ((root 'set!) '(private control federation-key) pending)
           ((root 'set!) '(private control federation-pending) #f))
         (let ((endpoint ((root 'get) '(private control interface-url))))
           (when (string? endpoint)
             (let* ((ledger (sync-eval ledger-node))
                    (federation (sync-eval federation-node))
                    (offer ((federation '~signed-offer) ledger endpoint sign #f)))
               ((root 'set!) '(private control federation-head-signature) (cadar offer)))))
         step))))

  (define operation-bindings
    `((define operation-instance #f)
      (define (open-operation)
        (or operation-instance
            (let ((instance (,(eval operation) ~named-fields ~method-arguments ~envelope-fields ~authorized? ~ledger-hook ~indexed-outbound-route ~outbound-working-route ~recorded-arguments ~require-working-principal)))
              (set! operation-instance instance)
              instance)))
      ,@(map (lambda (name)
               `(define (,name . arguments)
                  (apply ((open-operation) ',name) arguments)))
             '(~program-value? ~encode-prepared ~decode-prepared ~query-plan))
      (define (~prepare-operation . arguments)
        (apply ((open-operation) 'prepare) arguments))
      (define (~apply-operation! . arguments)
        (apply ((open-operation) 'apply!) arguments))
      (define (~resume-operation pending answer)
        (((open-operation) 'resume) pending answer))
      (define (~stage-management! . arguments)
        (apply ((open-operation) 'manage!) arguments))))

  (define (installed-handler arguments body)
    `(lambda ,arguments
       (let* ((initial-ledger ((root 'get) '(root object ledger)))
              (initial-hooks ((root 'get) '(private control hooks)))
              (ledger-node initial-ledger)
              (hooks-node initial-hooks)
              (federation-node ((root 'get) '(root object federation))))
         ,@operations
         ,@operation-bindings
         (let ((result (let () ,@body)))
           ;; Read-only outer handlers must not overwrite an inner commit.
           (unless (equal? initial-ledger ledger-node)
             ((root 'set!) '(root object ledger) ledger-node))
           (unless (equal? initial-hooks hooks-node)
             ((root 'set!) '(private control hooks) hooks-node))
           result))))

  (define (setting key) (cadr (assq key config)))
  (define root-secret (setting 'root-secret))
  (define interface-url (assq 'interface-url config))
  (when interface-url
    (let ((url (cadr interface-url)))
      (unless (and (string? url)
                   (let ((start (cond ((and (> (length url) 7) (string=? (substring url 0 7) "http://")) 7)
                                      ((and (> (length url) 8) (string=? (substring url 0 8) "https://")) 8)
                                      (else #f))))
                     (and start (not (memv (string-ref url start) '(#\/ #\@)))
                          (let check ((i start))
                            (or (= i (length url))
                                (and (not (memv (string-ref url i) '(#\? #\# #\space #\tab #\newline #\return)))
                                     (check (+ i 1))))))))
        (error 'argument-error "Expected an exact public HTTP(S) Interface URL"))))
  (set! standard (eval standard))
  (set! map-source (eval map-source))
  (set! chain (eval chain))
  (set! ledger (eval ledger))
  (set! federation (eval federation))
  (set! routes (eval routes))
  (set! authorization (eval authorization))
  (define owner-verifier (sync-hash (expression->byte-vector (setting 'interface-secret))))
  (if (equal? owner-verifier (sync-hash (expression->byte-vector root-secret)))
      (error 'argument-error "Root and Interface credentials must differ"))

  (define (install-control request)
    (let ((result (sync-call request #t)))
      (if (and (pair? result) (eq? (car result) 'error)) (apply error (cdr result)))
      result))

  (install-control `(,root ,root-secret fresh))
  (install-control
   `(*call* ,root-secret
     (lambda (root)
       (let* ((standard (eval ',standard))
              (map-node (standard 'init ',map-source))
              (chain-node (standard 'init ',chain))
              (ledger (sync-eval (standard 'init ',ledger
                                 (list (standard 'init (standard 'class)) map-node map-node chain-node chain-node)))))
         ((ledger 'create!) (expression->byte-vector 'context) (expression->byte-vector 'routes) ',routes)
         ((ledger 'create!) (expression->byte-vector 'context) (expression->byte-vector 'authorization) ',authorization)
         ((root 'set!) '(root object ledger) (ledger))
         ((root 'set!) '(root object federation) (standard 'init ',federation))
         ((root 'set!) '(private control hooks) (expression->byte-vector '()))
         ((root 'set!) '(interface verifier) ,owner-verifier)
         ((root 'set!) '(private control interface-url) ,(and interface-url (cadr interface-url)))
         ((root 'set!) '(private control federation-head-signature) #f)
         ((root 'set!) '(private control continuation-secret) (random-byte-vector 32))
         ((root 'set!) '(private control federation-key) #f)
         ((root 'set!) '(private control federation-pending) (crypto-generate (random-byte-vector 32)))
         ((root 'set!) '(interface root-verifier) ,(sync-hash (expression->byte-vector root-secret)))
         ((root 'set!) '(root signing salt) ,(random-byte-vector 32))
         ((root 'set!) '(root handler secret)
          (expression->byte-vector
           ',(installed-handler '(root old-secret new-secret)
             '(
              (when (equal? (sync-hash (expression->byte-vector new-secret))
                            ((root 'get) '(interface verifier)))
                (error 'argument-error "Root and Interface credentials must differ"))
              (unless (equal? old-secret new-secret)
                (let* ((salt ((root 'get) '(root signing salt)))
                       (derive (lambda (secret)
                                 (crypto-generate
                                  (expression->byte-vector
                                   (list 'sync-web/journal-signing-key/v1 salt
                                         (sync-hash (expression->byte-vector secret)))))))
                       (old (derive old-secret))
                       (new (derive new-secret)))
                  (publish-with-federation root (car new)
                   (lambda (bytes) (crypto-sign (cdr new) bytes))
                   (lambda (bytes) (crypto-sign (cdr old) bytes)))))
              ((root 'set!) '(interface root-verifier) (sync-hash (expression->byte-vector new-secret)))))))
         #t))))
  (install-control
   `(*set-step* ,root-secret
     ,(installed-handler '(root secret query)
       '(
         (define (dispatch method options)
           (sync-call (list '*step* secret (list 'publication-hook method options)) #t))
         (define (publication-dispatch method options)
           (let ((report (dispatch method options)))
             (if (and (eq? method 'evaluate!) (~evaluation-report? report))
                 (~complete-evaluation report
                  (list '(function evaluate!) (list 'arguments (~recorded-arguments options)))
                  (lambda (method options)
                    (let ((result (dispatch method options)))
                      (if (and (eq? method 'evaluate!) (~evaluation-report? result)) (car result) result))))
                 report)))
         (cond
           ((null? query)
            ;; Root authentication also guards the private write transition.
            (let ((step (sync-call (list '*step* secret '(publish)) #t)))
              (when (integer? step)
                (catch #t
                  (lambda ()
                    (~journal-hook 'journal-step-publication publication-dispatch (list step)))
                  (lambda args #f)))
              step))
           ((and (proper-list? query) (= (length query) 3) (eq? (car query) 'publication-hook))
            ;; Reenter through the Root-authenticated step, not the owner query handler.
            (let ((options (caddr query)))
              (case (cadr query)
                ((evaluate!) (~evaluate #f options #t))
                ((configure!)
                 (let ((fields (~named-fields options '(:path :value))))
                   (unless (equal? (assq :path fields) '(:path (hooks ledger-step-preparation)))
                     (error 'authorization-error "Publication hook cannot configure this path"))
                   (apply configure! options)))
                (else (error 'authorization-error "Operation is not available to publication hooks")))))
           ((equal? query '(publish))
            (let* ((keys (crypto-generate
                          (expression->byte-vector
                           (list 'sync-web/journal-signing-key/v1 ((root 'get) '(root signing salt))
                                 (sync-hash (expression->byte-vector secret)))))))
              (publish-with-federation root (car keys)
               (lambda (bytes) (crypto-sign (cdr keys) bytes)) #f)))
           (else (error 'control-query-error "Unexpected Control step arguments")))))))
  (install-control
   `(*set-query* ,root-secret
     ,(installed-handler '(root query)
       `((define (fresh-codec)
           (let ((standard (eval ',standard)))
             (sync-eval (standard 'init (standard 'class)))))
         (let* ((continuation-tag
               (lambda (request)
                 ;; HMAC-SHA256 with a dedicated 32-byte key; authenticate the complete inner request.
                 (let ((key ((root 'get) '(private control continuation-secret)))
                       (inner (make-byte-vector 64 54))
                       (outer (make-byte-vector 64 92)))
                   (do ((i 0 (+ i 1))) ((= i 32))
                     (byte-vector-set! inner i (logxor 54 (byte-vector-ref key i)))
                     (byte-vector-set! outer i (logxor 92 (byte-vector-ref key i))))
                   (sync-hash
                    (append outer
                            (sync-hash (append inner
                                               (expression->byte-vector
                                                (list (case (cadr (assq 'function request))
                                                        ((stage-bridge-head-inner!) 'sync-web/control-stage-bridge-head-inner/v1)
                                                        ((resume-federated-inner!) 'sync-web/control-resume-federated-inner/v1)
                                                        ((resume-owner-inner!) 'sync-web/control-resume-owner-inner/v1)
                                                        (else 'sync-web/control-evaluate-inner/v1))
                                                      request)))))))))
              (call-inner
               (lambda (request)
                 (sync-call (cons (list 'continuation (continuation-tag request)) request) #t)))
              (resume-owner
               (lambda (prepared)
                 (let* ((codec (fresh-codec))
                        (report (call-inner
                                 (list '(function resume-owner-inner!)
                                       (list 'arguments
                                             (list ((root 'get) '(interface verifier))
                                                   (~encode-prepared codec (car prepared))
                                                   (map (lambda (slice) ((codec 'serialize) slice #f))
                                                        (cadr prepared))))))))
                   (if (and (pair? report) (eq? (car report) 'error)) (list report #f) report))))
              (outer-evaluate
               (and (configure! :path '(hooks journal-evaluate-mutation))
                    (lambda ()
                      (let* ((function (assq 'function query))
                             (authentication (assq 'authentication query))
                             (report (call-inner
                                      (map (lambda (field)
                                             (if (eq? field function) '(function evaluate-inner!) field))
                                           query))))
                        (~complete-evaluation report (let operation ((fields query))
                                                       (cond ((null? fields) '())
                                                             ((eq? (car fields) authentication) (operation (cdr fields)))
                                                             (else (cons (car fields) (operation (cdr fields))))))
                         (lambda (method options)
                           (let ((arguments (list 'arguments (~recorded-arguments options))))
                             (if (eq? method 'evaluate!)
                                 (call-inner (list '(function evaluate-inner!) arguments authentication))
                                 (sync-call (list (list 'function method) arguments authentication) #t)))))))))
              (exchange-head
               (lambda (endpoint)
                 (let* ((codec (fresh-codec))
                        (established? (~bridge-established? endpoint))
                        (offer
                         (if established?
                             (~acquire-bridge-head codec endpoint
                              (lambda (approved signer)
                                (sync-remote approved (list '(function read-federation-head)
                                                            (list 'arguments signer)))))
                             (let ((local ((root 'get) '(private control interface-url))))
                               (unless local
                                 (error 'federation-endpoint-error "No public Interface URL configured"))
                               (unless ((root 'get) '(private control federation-head-signature))
                                 (error 'availability-error "No signed Federation head published"))
                               (~acquire-first-bridge-head codec endpoint 'outbound
                                (lambda (approved)
                                  (sync-remote approved (list '(function accept-federation-head)
                                                               (list 'arguments local)))))))))
                   (call-inner (list '(function stage-bridge-head-inner!)
                                     (list 'arguments (list (list 'endpoint endpoint) (list 'offer offer)
                                                            (list 'direction (and (not established?) 'outbound))))
                                     (assq 'authentication query))))))
              (owner-configure
               (lambda (options)
                 (let* ((fields (~named-fields options '(:path :value)))
                        (path (assq :path fields))
                        (value (assq :value fields))
                        (setting (and path (cadr path))))
                   (when (member path '((:path (private control continuation-secret))
                                        (:path (private control federation-pending))))
                     (error 'authorization-error "Continuation secret is not a Control setting"))
                   (cond
                     ((and (proper-list? setting) (= (length setting) 3)
                           (equal? (list (car setting) (cadr setting)) '(federation exchange)))
                      (unless (and (string? (caddr setting)) (equal? value '(:value #t)))
                        (error 'argument-error "Expected an exact exchange endpoint and value #t"))
                      (exchange-head (caddr setting)))
                     ((equal? path '(:path (private control federation-key)))
                       (begin
                         (unless (equal? value '(:value rotate))
                           (error 'authorization-error "Federation key is only available for rotation"))
                         (unless ((root 'get) '(private control federation-pending))
                           ((root 'set!) '(private control federation-pending) (crypto-generate (random-byte-vector 32))))
                         #t))
                     (else
                       (if (not (equal? path '(:path (private control administrator-secret))))
                       (apply configure! options)
                       (if (not value) (error 'authorization-error "Administrator credential cannot be read")
                           (let* ((secret (cadr value))
                                  (verifier (sync-hash (expression->byte-vector secret))))
                             (unless (and (string? secret) (not (equal? secret "")))
                               (error 'argument-error "Expected a nonempty Interface secret"))
                             (when (equal? verifier ((root 'get) '(interface root-verifier)))
                               (error 'argument-error "Root and Interface credentials must differ"))
                             ((root 'set!) '(interface verifier) verifier)
                             #t))))))))
              (stage-head
               (lambda (options)
                 (let* ((fields (~named-fields options '(:endpoint :offer :direction)))
                        (endpoint (assq :endpoint fields))
                        (offer (assq :offer fields))
                        (direction (assq :direction fields))
                        (standard (eval ',standard)))
                   (unless (and endpoint offer)
                     (error 'control-query-error "Expected bridge endpoint and signed offer"))
                   (~stage-bridge-head!
                    (sync-eval (standard 'init (standard 'class))) (cadr endpoint) (cadr offer)
                    (and direction (cadr direction))))))
              (read-head
               (lambda (signer)
                 (let ((endpoint ((root 'get) '(private control interface-url)))
                       (signature ((root 'get) '(private control federation-head-signature))))
                   (unless endpoint
                     (error 'federation-endpoint-error "No public Interface URL configured"))
                   (unless signature
                     (error 'availability-error "No signed Federation head published"))
                   (let* ((codec (fresh-codec))
                          (ledger (sync-eval ledger-node))
                          (federation (sync-eval federation-node))
                          (offer ((federation '~signed-offer) ledger endpoint (lambda (bytes) signature) signer)))
                     ((federation '~encode-offer) codec offer)))))
              (accept-head
               (lambda (endpoint)
                 (let* ((reply (read-head #f))
                        (standard (eval ',standard))
                        (codec (sync-eval (standard 'init (standard 'class))))
                        (offer (~acquire-first-bridge-head codec endpoint 'inbound
                                (lambda (approved)
                                  (sync-remote approved '((function read-federation-head))))))
                        (result (call-inner (list '(function stage-bridge-head-inner!)
                                                 (list 'arguments (list endpoint offer))))))
                   (if (eq? result #t) reply result))))
              (read-terminal-route
               (lambda (step route)
                 (unless (and (integer? step) (>= step 0) (proper-list? route) (pair? route))
                   (error 'control-query-error "Invalid terminal route proof coordinates"))
                 (let* ((codec (fresh-codec))
                        (ledger (sync-eval ledger-node))
                        (proof ((ledger 'recall) #f step (expression->byte-vector 'context)
                                (expression->byte-vector 'routes) -1 'principal (list route) :proof? 'prefix)))
                   (unless (symbol? (cadr proof))
                     (error 'authorization-error "No published reverse route at the witnessed terminal"))
                   ((codec 'serialize) (car proof) #f))))
              (read-route-hop
               (lambda (digest head step endpoint)
                 (unless (and (byte-vector? digest) (integer? head) (integer? step)
                              (<= 0 step head) (string? endpoint))
                   (error 'control-query-error "Invalid route hop proof coordinates"))
                 (let* ((codec (fresh-codec))
                        (ledger (sync-eval ledger-node))
                        (proof ((ledger 'recall) #f step (expression->byte-vector 'bridges)
                                (expression->byte-vector endpoint) -1 'latest-head :ceiling head :proof? 'prefix)))
                   (unless (equal? digest (sync-digest (car proof)))
                     (error 'integrity-error "Route hop proof does not match the requested head"))
                   ((codec 'serialize) (car proof) #f))))
              (read-sender-key
               (lambda (step)
                 (unless (and (integer? step) (>= step 0))
                   (error 'control-query-error "Invalid Federation key proof step"))
                 (let* ((codec (fresh-codec))
                        (ledger (sync-eval ledger-node))
                        (proof ((ledger 'recall) #f step (expression->byte-vector 'ledger)
                                (expression->byte-vector 'crypto) #f 'federation-public-key :proof? 'prefix)))
                   ((codec 'serialize) (car proof) #f))))
              (route-hop-fetcher
               (lambda (codec)
                 (lambda (supplier digest head step endpoint)
                   (let ((wire (sync-remote supplier (list '(function read-federation-route-hop)
                                                            (list 'arguments (list digest head step endpoint))))))
                     (when (and (pair? wire) (eq? (car wire) 'error))
                       (error 'availability-error "Relay did not supply route evidence"))
                     ((codec 'deserialize) wire)))))
              (terminal-route-fetcher
               (lambda (codec)
                 (lambda (destination step route)
                   (let ((wire (sync-remote destination (list '(function read-federation-terminal-route)
                                                            (list 'arguments (list step route))))))
                     (when (and (pair? wire) (eq? (car wire) 'error))
                       (error 'availability-error "Terminal did not supply route evidence"))
                     ((codec 'deserialize) wire)))))
              (outbound-context
               (lambda ()
                 (let ((local ((root 'get) '(private control interface-url)))
                       (key ((root 'get) '(private control federation-key))))
                   (unless local (error 'federation-endpoint-error "No public Interface URL configured"))
                   (unless key (error 'availability-error "No active Federation signing key"))
                   (list local (lambda (bytes) (crypto-sign (cdr key) bytes))))))
              (outbound-evaluate
               (lambda (working expression step)
                 (let* ((context (outbound-context)) (codec (fresh-codec)))
                   (((sync-eval federation-node) 'request-evaluation) (sync-eval ledger-node)
                    (list (car context) working) expression step (cadr context)
                    (lambda (endpoint body signature)
                      (let ((response (sync-remote endpoint (list '(function federated-evaluation)
                                                                  (list 'arguments (list body signature))))))
                        (if (and (pair? response) (eq? (car response) 'error)) response
                            (cadr (~decode-prepared codec response)))))
                    (list (route-hop-fetcher codec) (terminal-route-fetcher codec))))))
              (outbound-recall
               (lambda (ledger spec evidence)
                 (let ((codec (fresh-codec)))
                   (((sync-eval federation-node) 'resolve-recall-step) ledger spec evidence
                    (list outbound-context (route-hop-fetcher codec) (terminal-route-fetcher codec)
                    (lambda (destination body signature)
                      (let ((wire (sync-remote destination (list '(function federated-recall)
                                                                (list 'arguments (list body signature))))))
                        (when (and (pair? wire) (eq? (car wire) 'error))
                          (error 'availability-error "Terminal did not supply recall evidence"))
                        ((codec 'deserialize) wire))))))))
              (with-inbound-witnesses
               (lambda (codec body signature dispatch)
                 (apply dispatch
                  (((sync-eval federation-node) 'inbound-witnesses)
                   (sync-eval ledger-node) ((root 'get) '(private control interface-url)) body signature
                   (route-hop-fetcher codec)
                   (lambda (sender step)
                     (let ((wire (sync-remote sender
                                  (list '(function read-federation-sender-key) (list 'arguments step)))))
                       (when (and (pair? wire) (eq? (car wire) 'error))
                         (error 'availability-error "Sender did not supply key evidence"))
                       ((codec 'deserialize) wire)))))))
              (inbound-evaluate
               (lambda (body signature)
                 (let* ((codec (fresh-codec))
                        (prepared (with-inbound-witnesses codec body signature
                                   (lambda (route sender-head sender-step key-proof terminal-head terminal-step)
                                     (~prepare-signed-evaluation codec route
                                      sender-head sender-step key-proof terminal-head terminal-step terminal-head
                                      body signature (lambda (verified) (list (list-ref verified 4) (cadddr verified)))
                                      outbound-recall))))
                        (report (call-inner (list '(function resume-federated-inner!) (list 'arguments prepared)))))
                   (if (and (pair? report) (eq? (car report) 'error)) report
                       (~encode-prepared codec (list 'value (car report)))))))
              (inbound-recall
               (lambda (body signature)
                 (let* ((codec (fresh-codec)))
                   (with-inbound-witnesses codec body signature
                    (lambda (route sender-head sender-step key-proof terminal-head terminal-step)
                      (let ((anchor (cadddr body)))
                        (unless (and (proper-list? anchor) (= (length anchor) 2)
                                     (integer? (car anchor)) (>= (car anchor) 0) (byte-vector? (cadr anchor)))
                          (error 'control-query-error "Invalid historical recall head"))
                        ((codec 'serialize)
                         (~serve-signed-recall route sender-head sender-step key-proof
                          terminal-head terminal-step terminal-head anchor body signature
                          (lambda (verified)
                            (let ((coordinates (list-ref verified 4)))
                              (unless (and (proper-list? coordinates) (= (length coordinates) 6))
                                (error 'control-query-error "Expected flat recall coordinates"))
                              coordinates))) #f)))))))
              (tag (and (pair? query) (pair? (car query)) (eq? (caar query) 'continuation) (car query)))
              (request (if tag (cdr query) query))
              (continuation?
               (and tag (proper-list? tag) (= (length tag) 2) (byte-vector? (cadr tag))
                    (= (length (cadr tag)) 32) (proper-list? request)
                    (member (assq 'function request)
                            '((function evaluate-inner!) (function stage-bridge-head-inner!)
                              (function resume-federated-inner!) (function resume-owner-inner!)))
                    (let ((expected (continuation-tag request)) (supplied (cadr tag)))
                      (let compare ((i 0) (difference 0))
                        (if (= i 32) (zero? difference)
                            (compare (+ i 1) (logior difference
                                              (logxor (byte-vector-ref expected i)
                                                      (byte-vector-ref supplied i)))))))))
              (owner-request
               (lambda (authenticated?)
                 (~owner-request request ((root 'get) '(interface verifier))
                  outer-evaluate owner-configure authenticated? stage-head outbound-evaluate outbound-recall
                  resume-owner)))
              (peer-request
               (lambda ()
                 (cond
                   ((equal? request '((function read-federation-head))) (list (read-head #f) #f))
                   ((and (proper-list? request) (= (length request) 2)
                         (equal? (car request) '(function read-federation-head))
                         (let ((field (cadr request)))
                           (and (proper-list? field) (= (length field) 2) (eq? (car field) 'arguments)
                                (let ((signer (cadr field)))
                                  (and (proper-list? signer) (= (length signer) 2)
                                       (byte-vector? (car signer))
                                       (or (not (cadr signer)) (integer? (cadr signer))))))))
                    (list (read-head (cadadr request)) #f))
                   ((and (proper-list? request)
                         (equal? (assq 'function request) '(function accept-federation-head)))
                    (~envelope-fields request '(function arguments))
                    (let ((arguments (assq 'arguments request)))
                      (unless (and arguments (string? (cadr arguments)))
                        (error 'control-query-error "Expected a first-contact endpoint selector"))
                      (list (accept-head (cadr arguments)) #f)))
                   ((and (proper-list? request)
                         (member (assq 'function request)
                                 '((function read-federation-terminal-route) (function read-federation-route-hop)
                                   (function read-federation-sender-key) (function federated-evaluation)
                                   (function federated-recall))))
                    (~envelope-fields request '(function arguments))
                    (let ((arguments (assq 'arguments request)))
                      (define (invoke handler count message)
                        (unless (and arguments (proper-list? (cadr arguments)) (= (length (cadr arguments)) count))
                          (error 'control-query-error message))
                        (apply handler (cadr arguments)))
                      (list (case (cadr (assq 'function request))
                              ((read-federation-terminal-route)
                               (invoke read-terminal-route 2 "Invalid terminal route proof arguments"))
                              ((read-federation-route-hop)
                               (invoke read-route-hop 4 "Invalid route hop proof arguments"))
                              ((read-federation-sender-key)
                               (unless arguments (error 'control-query-error "Expected a Federation key proof step"))
                               (read-sender-key (cadr arguments)))
                              ((federated-recall)
                               (invoke inbound-recall 2 "Invalid federated invocation arguments"))
                              ((federated-evaluation)
                               (invoke inbound-evaluate 2 "Invalid federated invocation arguments"))) #f)))
                   (else (owner-request #f)))))
              (continuation-request
               (lambda ()
                 (cond
                   ;; Only the locally tagged, reverse-observed inbound request may use this shape.
                   ((and (equal? (assq 'function request) '(function stage-bridge-head-inner!))
                         (not (assq 'authentication request)))
                    (~envelope-fields request '(function arguments))
                    (let ((arguments (assq 'arguments request)))
                      (unless (and arguments (proper-list? (cadr arguments)) (= (length (cadr arguments)) 2))
                        (error 'control-query-error "Invalid inbound bridge continuation arguments"))
                      (list (stage-head (list :endpoint (caadr arguments) :offer (cadadr arguments)
                                              :direction 'inbound)) #f)))
                   ((and (proper-list? request)
                         (equal? (assq 'function request) '(function resume-federated-inner!)))
                    (begin
                       (~envelope-fields request '(function arguments))
                       (let ((arguments (assq 'arguments request)))
                         (unless (and arguments (proper-list? (cadr arguments)) (= (length (cadr arguments)) 4))
                           (error 'control-query-error "Invalid federated continuation arguments"))
                         (list (apply ~resume-prepared-federated!
                                      (fresh-codec) (cadr arguments)) #f))))
                   ((and (proper-list? request)
                         (equal? (assq 'function request) '(function resume-owner-inner!)))
                    (~envelope-fields request '(function arguments))
                    (let ((arguments (cadr (assq 'arguments request))))
                      (unless (and (proper-list? arguments) (= (length arguments) 3)
                                   (equal? (car arguments) ((root 'get) '(interface verifier))))
                        (error 'authentication-error "Owner authorization changed before re-entry"))
                      (let* ((codec (fresh-codec)))
                        (list (~commit-operation (sync-eval ledger-node)
                               (list #f '() (~decode-prepared codec (cadr arguments))
                                     (map (codec 'deserialize) (caddr arguments))))
                              #f))))
                   ((member (assq 'function request)
                            '((function evaluate-inner!) (function stage-bridge-head-inner!)))
                    (owner-request #t))
                   (else (error 'authentication-error "Control continuation authentication failed")))))
              (report
               (cond (continuation? (continuation-request))
                     (tag (error 'authentication-error "Control continuation authentication failed"))
                     ((and (proper-list? request)
                           (member (assq 'function request)
                                   '((function resume-owner-inner!) (function resume-federated-inner!))))
                      (error 'authentication-error "Control continuation authentication failed"))
                     (else (peer-request)))))
         (car report))))))
  "Installed local Control")
