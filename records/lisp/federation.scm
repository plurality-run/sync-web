(define-class (federation)
  (define-method (*init* self)
    (set! (self '(1)) (expression->byte-vector '())))

  (define-method (policies self)
    (let ((settings (byte-vector->expression (self '(1)))))
      (if (and (pair? settings) (eq? (caar settings) 'accept-unmatched?)) (cdr settings) settings)))

  (define-method (accept-unmatched! self . update)
    (let* ((settings (byte-vector->expression (self '(1))))
           (default (assq 'accept-unmatched? settings)))
      (cond ((null? update) (and default (cadr default)))
            ((or (pair? (cdr update)) (not (boolean? (car update))))
             (error 'argument-error "Expected a boolean inbound default"))
            (else
             (let ((rest ((self 'policies))))
               (set! (self '(1)) (expression->byte-vector
                                  (if (car update) (cons '(accept-unmatched? #t) rest) rest))))
             #t))))

  (define-method (configure! self endpoint . update)
    ;; Keep policy by exact endpoint; an omitted update reads, #f removes the override.
    (unless (and (string? endpoint)
                 (or (and (> (length endpoint) 7) (string=? (substring endpoint 0 7) "http://"))
                     (and (> (length endpoint) 8) (string=? (substring endpoint 0 8) "https://"))))
      (error 'argument-error "Expected an HTTP(S) bridge endpoint"))
    (let* ((policies (byte-vector->expression (self '(1))))
           (entry (assoc endpoint policies)))
      (cond ((null? update) (and entry (cadr entry)))
            ((or (pair? (cdr update)) (not (memq (car update) '(#f accept connect block))))
             (error 'argument-error "Expected accept, connect, block, or #f"))
            (else
             (let ((rest (let without ((entries policies))
                           (cond ((null? entries) '())
                                 ((equal? (caar entries) endpoint) (cdr entries))
                                 (else (cons (car entries) (without (cdr entries))))))))
               (set! (self '(1)) (expression->byte-vector
                                   (cond ((not (car update)) rest)
                                         ((and (pair? rest) (eq? (caar rest) 'accept-unmatched?))
                                          (cons (car rest) (cons (list endpoint (car update)) (cdr rest))))
                                         (else (cons (list endpoint (car update)) rest))))))
             #t))))

  (define-method (~bridge-established? self ledger endpoint)
    (and ((self '~checkpoint) ledger endpoint) #t))

  (define-method (acquire-head self ledger endpoint direction exchange)
    (case direction
      ((#f) ((self 'exchange-head) ledger endpoint exchange))
      ((inbound) ((self '~observe-first-head) ledger endpoint exchange))
      ((outbound) ((self '~exchange-first-head) ledger endpoint exchange))
      (else (error 'control-query-error "Invalid first-contact direction"))))

  (define-method (~acquire-bridge-head self ledger codec endpoint exchange)
    ;; Carry only serialized evidence from the read-only handler to re-entry.
    (let ((wire #f))
      ((self 'acquire-head) ledger endpoint #f
       (lambda (destination signer)
         (set! wire (exchange destination signer))
         ((self '~decode-offer) codec wire)))
      wire))

  (define-method (~acquire-first-bridge-head self ledger codec approved-endpoint direction read)
    (let ((observed
           ((self 'acquire-head) ledger approved-endpoint direction
            (lambda (destination)
              (let ((offer ((self '~decode-offer) codec (read destination))))
                (unless (null? (cadr offer))
                  (error 'control-query-error "First contact does not accept handoff evidence"))
                (car offer))))))
      ((self '~encode-offer) codec (list (cadr observed) '()))))

  (define-method (stage-head! self ledger endpoint direction offer)
    (case direction
              ((inbound-refresh outbound-refresh)
               ((self '~require-first-contact) endpoint (if (eq? direction 'inbound-refresh) 'inbound 'outbound))
               (apply (self 'receive-head) ledger endpoint offer))
              ((inbound outbound)
               (unless (null? (cadr offer))
                 (error 'control-query-error "First contact does not accept handoff evidence"))
               ((self (if (eq? direction 'inbound) '~admit-first-head! '~complete-first-exchange!))
                ledger endpoint (car offer)))
              (else (error 'control-query-error "Invalid bridge continuation direction"))))

  (define-method (verify-evaluation self ledger sender-witness terminal-witness body signature)
    ((self '~verify-invocation) ledger sender-witness terminal-witness 'evaluate body signature))

  (define-method (verify-recall self ledger sender-witness terminal-witness body signature)
    ((self '~verify-invocation) ledger sender-witness terminal-witness 'recall body signature))

  (define-method (~verify-invocation self ledger sender-witness terminal-witness kind body signature)
    (apply (self '~verify-request) ledger (append sender-witness (list kind body signature)))
    (apply (self '~verify-terminal-step) ledger terminal-witness)
    (list (caddr terminal-witness) body))

  (define-method (exchange-head self ledger endpoint exchange)
    ;; Acquisition is read-only. The owner re-entry must call receive-head again.
    ((self '~require-unblocked) endpoint)
    (let ((prior ((self '~checkpoint) ledger endpoint)))
      (unless prior (error 'authorization-error "Bridge is not established"))
      (let* ((signer (byte-vector->expression (sync-car prior)))
             (response (exchange endpoint signer)))
        ((self 'verify-head) ledger endpoint (car signer) (cadr signer)
         (car response) (cadr response))
        response)))

  (define-method (receive-head self ledger endpoint observation handoffs)
    ((self '~require-unblocked) endpoint)
    ;; This path refreshes established custody only; it cannot introduce a key.
    ((self '~retain-observation!) ledger endpoint observation handoffs #f))

  (define-method (verify-head self ledger endpoint expected-key previous-rotation observation handoffs)
    ;; Verify signer succession, not ancestry between separately observed chains.
    (let* ((namespace (expression->byte-vector 'ledger))
           (resource (expression->byte-vector 'crypto))
           (verify (lambda (slice key)
                     ((ledger 'recall) #f -1 namespace resource #f 'verify (list slice key))))
           (rotation (lambda (slice)
                       ((ledger 'recall) slice -1 namespace resource #f 'rotation))))
      (let follow ((remaining handoffs) (key expected-key) (pointer previous-rotation))
        (if (null? remaining)
            (let ((head (car observation)) (signature (cadr observation)))
              (unless (and (verify head key)
                           (crypto-verify key signature
                             ((self '~endpoint-head-bytes) endpoint head)))
                (error 'integrity-error "Invalid signed endpoint or Ledger head"))
              (list key pointer))
            (let* ((entry (car remaining)) (slice (car entry)) (next-key (cadr entry)))
              (unless (verify slice next-key)
                (error 'integrity-error "Invalid Ledger rotation entry"))
              (let* ((handoff (rotation slice))
                     (index (cadr (assq 'step ((ledger 'recall) slice -1 #f #f #f :metadata 'coordinates)))))
                (unless (and handoff (equal? (car handoff) index)
                             (or (not pointer) (> index pointer))
                             (equal? (cadr handoff) pointer)
                             (equal? (caddr handoff) key) (equal? (cadddr handoff) next-key)
                             (crypto-verify key (list-ref handoff 4)
                               (expression->byte-vector
                                (list 'sync-web/journal-key-rotation/v1 index pointer key next-key))))
                  (error 'integrity-error "Invalid Ledger signing-key handoff"))
                (follow (cdr remaining) next-key index)))))))

  (define-method (traverse-route self ledger anchor working historical (fetch #f) (historical-step #f))
    ;; Each optional indexed route is resolved independently against its witnessed views.
    (unless (or working historical)
      (error 'route-error "Expected a working or historical route"))
    (for-each
     (lambda (route)
       (when route
         (unless (proper-list? route) (error 'route-error "Expected an indexed route"))
         (let check ((rest route))
           (unless (and (pair? rest) (integer? (car rest)))
             (error 'route-error "Expected a route step"))
           (unless (null? (cdr rest))
             (unless (string? (cadr rest)) (error 'route-error "Expected a route endpoint"))
             (check (cddr rest))))))
     (list working historical))
    (list (and working ((self '~walk-committed-route) ledger anchor working fetch))
          (and historical ((self '~walk-committed-route) ledger anchor historical fetch historical-step))))

  (define-method (inbound-witnesses self ledger local body signature fetch-hop fetch-key)
    (unless local (error 'federation-endpoint-error "No public Interface URL configured"))
    (unless (and (proper-list? body) (= (length body) 5)
                 (pair? (car body)) (proper-list? (car body)) (equal? local (cadr body))
                 (integer? (caddr body)) (>= (caddr body) 0) (byte-vector? signature))
      (error 'authentication-error "Invalid federated request selector"))
    (let ((route (car body)) (step (caddr body)))
      (unless ((self 'granted-route?) ledger route)
        (error 'authorization-error "No current grants for this incoming route"))
      (let* ((terminal ((ledger 'recall) #f step #f #f #f :metadata 'coordinates :proof? 'prefix))
             (working (let index ((rest route))
                        (cons -1 (if (null? rest) '()
                                     (begin
                                       (unless (string? (car rest)) (error 'route-error "Expected an endpoint URL"))
                                       (cons (car rest) (index (cdr rest))))))))
             (sender (car ((self 'traverse-route) ledger #f working #f fetch-hop)))
             (selected (reverse (car sender))))
        (list route (cadr sender) (car selected) (fetch-key (cadr selected) (car selected))
              (car terminal) step))))

  (define-method (~outbound-witnesses self ledger local working historical fetch fetch-terminal historical-step trace (local-first? #f))
    (let* ((terminal ((self '~walk-committed-route) ledger #f working fetch #f #f local-first?))
           (read-view (and historical
                           ((self '~walk-committed-route) ledger #f historical fetch historical-step trace)))
           (resolved (reverse (car terminal)))
           (step (car resolved))
           (destination (cadr resolved))
           (route (let reverse-hops ((tail (cddr resolved)))
                    (if (null? (cdr tail)) (list local)
                        (cons (cadr tail) (reverse-hops (cddr tail)))))))
      ((self '~verify-terminal-step) ledger (cadr terminal) step route
       (fetch-terminal destination step route))
      (list read-view route destination step)))

  (define-method (request-evaluation self ledger working-route query step (sign #f) (send #f) (fetch #f))
    (unless (and sign send fetch) ((self '~unimplemented) 'request-evaluation))
    (let* ((witnesses ((self '~outbound-witnesses) ledger (car working-route) (cadr working-route)
                       #f (car fetch) (cadr fetch) #f #f))
           (route (cadr witnesses))
           (destination (caddr witnesses)))
      ((self '~send-evaluation) destination (list route destination (cadddr witnesses) step query) sign send)))

  (define-method (~request-evaluation-body self ledger working body (sign #f) (send #f) (fetch #f))
    (unless (and sign send) ((self '~unimplemented) 'request-evaluation))
    (let* ((selected (car ((self 'traverse-route) ledger #f working #f fetch)))
           (indexed (reverse (car selected))))
      (unless (pair? (cdr indexed))
        (error 'route-error "Federated evaluation requires a remote executor"))
      ((self '~send-evaluation) (cadr indexed) body sign send)))

  (define-method (handle-evaluation self ledger anchor step proof body signature dispatch)
    ;; The caller supplies an independently witnessed anchor, not one from the request.
    ((self '~verify-request) ledger anchor step proof 'evaluate body signature)
    (dispatch body))

  (define-method (resolve-recall-step self ledger recall-spec evidence transport)
    ;; The mediator owns authorization. Pause at each historical position before the next fetch.
    (let* ((routes (car recall-spec))
           (ceiling (cadr recall-spec))
           (read (caddr recall-spec))
           (owner? (cadddr recall-spec))
           (save? (car read))
           (historical (cadr routes))
           (namespace (expression->byte-vector (cadr read)))
           (resource (and (caddr read) (expression->byte-vector (caddr read))))
           (description? (not (list-ref read 4)))
           (state (cadddr read))
           (cache (if evidence (list-ref evidence 3) '()))
           (fetch (lambda (supplier digest head step endpoint)
                    (let* ((args (list supplier digest head step endpoint))
                           (entry (assoc args cache)))
                      (if entry (cadr entry)
                          (let ((proof ((cadr transport) supplier digest head step endpoint)))
                            (set! cache (cons (list args proof) cache))
                            proof))))))
      (let ((retained
             (and (not evidence) owner? (not save?)
                  (catch 'availability-error
                    (lambda ()
                      (let* ((view (cadr ((self 'traverse-route) ledger #f #f historical)))
                             (position (car (reverse (car view)))))
                        ((ledger 'recall) (cadr view) position namespace resource state
                         :metadata (and description? 'discovery))
                        (list (cadr view) position state #f '() '() #f)))
                    (lambda args #f)))))
        (cond
         (retained (list 'recall-ready retained))
         ((and evidence (eq? (caar evidence) 'terminal))
          (let* ((walk (car evidence))
                 (position (cadr walk))
                 (binding ((car transport)))
                 (working ((self '~outbound-witnesses) ledger (car binding) (car routes) #f
                           fetch (caddr transport) #f #f #t))
                 (destination (caddr working))
                 (step (car position))
                 (anchor (caddr position)))
            (unless (equal? destination (cadddr position))
              (error 'route-error "Historical and working recall must select the same terminal"))
            (let* ((body (list (cadr working) destination (cadddr working)
                               (list (cadr position) (sync-digest anchor)) (cons step (cdr read))))
                   (proof ((cadddr transport) destination body ((cadr binding) ((self '~request-bytes) 'recall body))))
                   (resolved (if (or owner? (not resource))
                                 (list ((self '~join-route-proof) anchor proof) state #f)
                                 ((self '~resolve-recall-proof) ledger anchor proof step namespace resource state)))
                   (slice (and save?
                               (let fold ((rest (caddr walk)) (proof proof))
                                 (if (null? rest) proof
                                     (fold (cdr rest) ((self '~enrich-route-slice) (caar rest) (cadar rest) proof)))))))
              (list 'recall-ready (list (car resolved) step (cadr resolved) (caddr resolved)
                                       (cadr evidence) (caddr evidence) slice)))))
         (else
          (let* ((walk ((self '~recall-route-step) ledger historical (and evidence (car evidence)) fetch save?))
                 (position (cadr walk)))
            (list 'recall-progress
                  (list walk
                        (append (if evidence (cadr evidence) '()) (list (car position)))
                        (append (if evidence (caddr evidence) '()) (list (if evidence (cadr position) ceiling)))
                        cache))))))))

  (define-method (request-recall self ledger anchor coordinates (sign #f) (fetch #f) (envelope #f) (check-read #f))
    (unless (and sign fetch) ((self '~unimplemented) 'request-recall))
    (apply (self '~acquire-recall) ledger anchor (append coordinates (list sign fetch envelope check-read))))

  (define-method (handle-recall self ledger anchor step proof body signature dispatch)
    ((self '~verify-request) ledger anchor step proof 'recall body signature)
    (dispatch body))

  (define-method (~route-position self ledger anchor supplier remaining selected)
    ;; Resolve the index from the witnessed size; the edge or terminal proof
    ;; supplies the selected history material, which may not be present yet.
    (let* ((coordinates ((ledger 'recall) anchor (car remaining) #f #f #f :metadata 'route-position))
           (step (cadr (assq 'step coordinates)))
           (head (cadr (assq 'latest-published-index coordinates))))
      (list step head anchor supplier (cdr remaining) selected)))

  (define-method (~route-edge self ledger position proof retain?)
    ;; A supplier can fill in a witnessed anchor, but cannot choose it.
    (let* ((step (car position))
           (anchor (caddr position))
           (remaining (list-ref position 4))
           (endpoint (car remaining))
           (view (if proof ((self '~join-route-proof) anchor (cadr proof)) anchor))
           (edge ((ledger 'recall) view step (expression->byte-vector 'bridges)
                  (expression->byte-vector endpoint) -1 'latest-head :proof? retain?))
           (checkpoint (if retain? (cadr edge) edge)))
      (list checkpoint endpoint (cdr remaining)
            (cons endpoint (cons step (list-ref position 5)))
            (and retain? (car edge)))))

  (define-method (~advance-route-edge self ledger position fetch retain? local-first?)
    (let ((supplier (cadddr position)))
      (if (and supplier fetch)
          (or (and local-first?
                   (catch 'availability-error
                     (lambda () ((self '~route-edge) ledger position #f retain?))
                     (lambda args #f)))
              ((self '~route-edge) ledger position
               (list 'proof (fetch supplier (sync-digest (caddr position)) (cadr position)
                                  (car position) (car (list-ref position 4)))) retain?))
          ((self '~route-edge) ledger position #f retain?))))

  (define-method (~recall-route-step self ledger indexed evidence fetch retain?)
    ;; Expose a position before consuming its outgoing witness. Evidence belongs to this recall only.
    (let* ((phase (and evidence (car evidence)))
           (frames (if evidence (caddr evidence) '()))
           (position
            (case phase
              ((#f) ((self '~route-position) ledger #f #f indexed '()))
              ((edge)
               (let ((next ((self '~advance-route-edge) ledger (cadr evidence) fetch retain? (not retain?))))
                 (when retain? (set! frames (cons (list (list-ref next 4) (car next)) frames)))
                 ((self '~route-position) ledger (car next) (cadr next) (caddr next) (cadddr next))))
              (else (error 'route-error "Unexpected recall route phase")))))
      (list (if (null? (list-ref position 4)) 'terminal 'edge) position frames)))

  (define-method (~walk-committed-route self ledger anchor indexed (fetch #f) (observe #f) (trace #f) (local-first? #f))
    (let walk ((anchor anchor) (supplier #f) (remaining indexed) (selected '()))
      (let* ((position ((self '~route-position) ledger anchor supplier remaining selected))
             (step (car position))
             (head (cadr position)))
        (when observe (observe step head))
        (if (null? (cdr remaining))
            (list (reverse (cons step selected)) anchor)
            (let ((edge ((self '~advance-route-edge) ledger position fetch (and trace #t) local-first?)))
              (when trace (trace (list-ref edge 4) (car edge)))
              (walk (car edge) (cadr edge) (caddr edge) (cadddr edge)))))))

  (define-method (~request-bytes self kind body)
    (expression->byte-vector (list 'sync-web/federation-request/v1 kind body)))

  (define-method (~verify-request self ledger anchor step proof kind body signature)
    (let* ((view ((self '~join-route-proof) anchor proof))
           (key ((ledger 'recall) view step (expression->byte-vector 'ledger)
                 (expression->byte-vector 'crypto) #f 'federation-public-key)))
      (unless (and (byte-vector? key) (crypto-verify key signature ((self '~request-bytes) kind body)))
        (error 'authentication-error "Invalid Federation request signature"))
      #t))

  (define-method (~join-route-proof self anchor proof)
    (unless (and (sync-node? proof) (equal? (sync-digest proof) (sync-digest anchor)))
      (error 'integrity-error "Route evidence does not match the witnessed head"))
    (sync-merge anchor proof))

  (define-method (~enrich-route-slice self slice witnessed evidence)
    ;; The slice traces one bridge lookup. Replace only material committed by that trace.
    (let* ((digest (sync-digest witnessed))
           (enriched ((self '~join-route-proof) witnessed evidence))
           (found #f)
           (result (let graft ((node slice))
                     (cond ((equal? (sync-digest node) digest)
                            (set! found #t)
                            (sync-merge node enriched))
                           ((sync-pair? node) (sync-cons (graft (sync-car node)) (graft (sync-cdr node))))
                           (else node)))))
      (unless (and found (equal? (sync-digest result) (sync-digest slice)))
        (error 'integrity-error "Retained route evidence does not match its bridge slice"))
      result))

  (define-method (~send-evaluation self endpoint body sign send)
    ;; Send directly to the executor selected by the witnessed route.
    (send endpoint body (sign ((self '~request-bytes) 'evaluate body))))

  (define-method (~acquire-recall self ledger anchor step namespace resource state method arguments sign fetch (envelope #f) (check-read #f))
    (let* ((read (list step namespace resource state method arguments))
           (body (if envelope (envelope read) read))
           (proof (fetch body (sign ((self '~request-bytes) 'recall body)))))
      ((self '~read-recall-proof) ledger anchor proof step
       (expression->byte-vector namespace) (expression->byte-vector resource) state method
       (apply append (map (lambda (entry) (list (symbol->keyword (car entry)) (cadr entry))) arguments)) check-read)))

  (define-method (~resolve-recall-proof self ledger anchor proof step namespace resource state)
    ;; Return the exact joined view alongside its coordinates, without invoking the resource.
    (let* ((view ((self '~join-route-proof) anchor proof))
           (coordinates ((ledger 'recall) view step namespace resource state :metadata 'coordinates)))
      (list view (cadr (assq 'state coordinates)) (cadr (assq 'state-head coordinates)))))

  (define-method (~read-recall-proof self ledger anchor proof step namespace resource state method arguments (check-read #f))
    (if check-read
        (let ((resolved ((self '~resolve-recall-proof) ledger anchor proof step namespace resource state)))
          (check-read (cadr resolved) (caddr resolved))
          ((ledger 'recall) (car resolved) step namespace resource (cadr resolved) method arguments))
        ((ledger 'recall) ((self '~join-route-proof) anchor proof) step namespace resource state method arguments)))

  (define-method (granted-route? self ledger route)
    (catch 'resource-error
      (lambda ()
        (pair? ((ledger 'call!) (expression->byte-vector 'context) (expression->byte-vector 'authorization)
                'authorizations (list route))))
      (lambda args #f)))

  (define-method (~verify-terminal-step self ledger anchor step reverse-route proof)
    ;; Verify the selected terminal independently of naming and current grants.
    (let ((coordinates ((ledger 'recall) ((self '~join-route-proof) anchor proof)
                        step #f #f #f :metadata 'coordinates)))
      (unless (equal? (assq 'step coordinates) (list 'step step))
        (error 'integrity-error "Terminal step does not match the witnessed selector"))
      #t))

  (define-method (~retain-observation! self ledger endpoint observation handoffs observed-key (observed-rotation #f))
    ;; Only a trusted exchange caller may supply a key observed at the endpoint.
    (let* ((namespace (expression->byte-vector 'bridges))
           (resource (expression->byte-vector endpoint))
           (prior ((self '~checkpoint) ledger endpoint))
           (signer (if prior (byte-vector->expression (sync-car prior)) (list observed-key observed-rotation))))
      (unless (car signer)
        (error 'authorization-error "Initial bridge key has not been observed"))
      (let* ((verified ((self 'verify-head) ledger endpoint (car signer) (cadr signer) observation handoffs))
             (latest (apply sync-cons observation))
             (first (if prior (sync-car (sync-cdr prior)) (sync-cons observed-key latest)))
             (trail (let retain ((remaining handoffs)
                                 (trail (if prior (sync-cdr (sync-cdr (sync-cdr prior))) (sync-null))))
                      (if (null? remaining) trail
                          (retain (cdr remaining) (sync-cons (apply sync-cons (car remaining)) trail)))))
             (checkpoint (sync-cons (expression->byte-vector verified)
                                    (sync-cons first (sync-cons latest trail)))))
        (if prior
            ((ledger 'call!) namespace resource 'observe! (list checkpoint))
            ((ledger 'create!) namespace resource
             '(define-class (bridge-checkpoint)
                (define-method (*init* self checkpoint) (set! (self '(1)) checkpoint))
                (define-method (checkpoint self) (self '(1)))
                (define-method (latest-head self)
                  (let ((head (self '(1 1 1 0 0))))
                    ;; A route proof needs the next head's loader and count.
                    (byte-vector->expression (sync-car (sync-cdr head)))
                    (sync-car head)
                    head))
                (define-method (observe! self checkpoint) (set! (self '(1)) checkpoint) #t))
             (list checkpoint))))))

  (define-method (~signed-offer self ledger endpoint sign expected-signer)
    ;; The signing closure is supplied by the trusted caller and never serialized.
    (let* ((namespace (expression->byte-vector 'ledger))
           (resource (expression->byte-vector 'crypto))
           (evidence (lambda (step)
                       ((ledger 'recall) #f step namespace resource #f 'verify :proof? #t)))
           (latest (evidence -1))
           (head (car latest))
           (key (cadr latest))
           (observation (list head (sign ((self '~endpoint-head-bytes) endpoint head))))
           (trail (if (not expected-signer) '()
                      (let follow ((index ((ledger 'recall) head -1 namespace resource #f 'rotation-index))
                               (key key) (trail '()))
                    (cond ((equal? (list key index) expected-signer) trail)
                          ((not index)
                           (error 'availability-error "Cannot supply the requested signing-key handoffs"))
                          (else
                           (let* ((entry (evidence index))
                                  (handoff ((ledger 'recall) (car entry) -1 namespace resource #f 'rotation)))
                             (unless (and handoff (equal? (car handoff) index)
                                          (or (not (cadr handoff)) (< (cadr handoff) index)))
                               (error 'integrity-error "Invalid published rotation pointer"))
                             (follow (cadr handoff) (caddr handoff) (cons entry trail)))))))))
      ((self 'verify-head) ledger endpoint
       (if expected-signer (car expected-signer) key) (and expected-signer (cadr expected-signer))
       observation trail)
      (list observation trail)))

  (define-method (~encode-offer self codec offer)
    (let ((observation (car offer)))
      (list (list ((codec 'serialize) (car observation) #f) (cadr observation))
            (map (lambda (entry) (list ((codec 'serialize) (car entry) #f) (cadr entry)))
                 (cadr offer)))))

  (define-method (~decode-offer self codec wire)
    (define (decode-entry entry)
      (unless (and (proper-list? entry) (= (length entry) 2) (byte-vector? (cadr entry)))
        (error 'serialization-error "Invalid signed offer entry"))
      (list ((codec 'deserialize) (car entry)) (cadr entry)))
    (unless (and (proper-list? wire) (= (length wire) 2) (proper-list? (cadr wire)))
      (error 'serialization-error "Invalid signed offer"))
    (list (decode-entry (car wire)) (map decode-entry (cadr wire))))

  (define-method (~require-first-contact self approved-endpoint direction (applicable-policy #f))
    (let ((policy (or ((self 'configure!) approved-endpoint) applicable-policy
                      (and (eq? direction 'inbound) ((self 'accept-unmatched!)) 'accept))))
      (unless (case direction
                ((outbound) (eq? policy 'connect))
                ((inbound) (eq? policy 'accept))
                (else #f))
        (error 'authorization-error "Bridge exchange is not allowed in this direction"))))

  (define-method (~observe-first-head self ledger approved-endpoint read-head (applicable-policy #f))
    ;; The approved URL is local input; the incoming exchange does not supply it or the key.
    ((self '~require-first-contact) approved-endpoint 'inbound applicable-policy)
    ((self '~verify-first-observation) ledger approved-endpoint (read-head approved-endpoint)))

  (define-method (~exchange-first-head self ledger approved-endpoint exchange (applicable-policy #f))
    ((self '~require-first-contact) approved-endpoint 'outbound applicable-policy)
    (when ((self '~checkpoint) ledger approved-endpoint)
      (error 'authorization-error "Bridge is already established"))
    ((self '~verify-first-observation) ledger approved-endpoint (exchange approved-endpoint)))

  (define-method (~verify-first-observation self ledger endpoint observation)
    (let ((key ((ledger 'recall) (car observation) -1 (expression->byte-vector 'ledger)
                (expression->byte-vector 'crypto) #f 'public-key)))
      ((self 'verify-head) ledger endpoint key #f observation '())
      (list key observation)))

  (define-method (~admit-first-head! self ledger approved-endpoint observation (applicable-policy #f))
    ((self '~stage-first-head!) ledger approved-endpoint observation 'inbound applicable-policy))

  (define-method (~complete-first-exchange! self ledger approved-endpoint observation (applicable-policy #f))
    ((self '~stage-first-head!) ledger approved-endpoint observation 'outbound applicable-policy))

  (define-method (~stage-first-head! self ledger approved-endpoint observation direction applicable-policy)
    ;; Trusted re-entry supplies either an independent read or the reply to our own exchange.
    ((self '~require-first-contact) approved-endpoint direction applicable-policy)
    (when ((self '~checkpoint) ledger approved-endpoint)
      (error 'authorization-error "Bridge is already established"))
    (let* ((head (car observation))
           (namespace (expression->byte-vector 'ledger))
           (resource (expression->byte-vector 'crypto))
           (key ((ledger 'recall) head -1 namespace resource #f 'public-key))
           (rotation ((ledger 'recall) head -1 namespace resource #f 'rotation-index)))
      ((self '~retain-observation!) ledger approved-endpoint observation '() key rotation)))

  (define-method (~require-unblocked self endpoint)
    (when (eq? ((self 'configure!) endpoint) 'block)
      (error 'authorization-error "Bridge endpoint is blocked")))

  (define-method (~checkpoint self ledger endpoint)
    (catch 'resource-error
      (lambda () ((ledger 'call!) (expression->byte-vector 'bridges)
                  (expression->byte-vector endpoint) 'checkpoint))
      (lambda args #f)))

  (define-method (~endpoint-head-bytes self endpoint head)
    (expression->byte-vector (list 'sync-web/federation-head/v1 endpoint (sync-digest head))))

  (define-method (~unimplemented self operation)
    (error 'federation-unimplemented "Federation operation is not implemented: ~S" operation)))
