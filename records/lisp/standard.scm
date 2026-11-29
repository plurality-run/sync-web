(let ((class '
(define-class (standard)
  ;; Standard class builds and manipulates sync objects generically.

  (define-method (make self class)
    ;; Build an uninitialized object shell from a define-class form.
    (if (not (eq? (car class) 'define-class))
        (error 'class-error "Expected define-class form, got: ~S" class))

    (let* ((name (caadr class))
           (methods (let loop ((body (cddr class)) (methods '()))
                      (cond ((null? body) (reverse methods))
                            ((string? (car body)) (loop (cdr body) methods))
                            (else (if (not (eq? (caar body) 'define-method))
                                      (error 'class-error
                                             "Expected define-method in class ~S, got: ~S" name (car body)))
                                  (loop (cdr body)
                                        (cons `(,(caadar body) (lambda* ,(cdadar body) ,@(cddar body))) methods))))))
           (descriptors
            (map (lambda (method)
                   (cons (car method)
                         (let loop ((formals (cdadr (cadr method))))
                           (cond ((null? formals) '())
                                 ((symbol? formals) (list (list 'rest formals)))
                                 ((eq? (car formals) :rest)
                                  (cons (list 'rest (cadr formals)) (loop (cddr formals))))
                                 ((eq? (car formals) :allow-other-keys) (loop (cdr formals)))
                                 ((pair? (car formals))
                                  (cons (list 'optional (caar formals)) (loop (cdr formals))))
                                 (else (cons (list 'required (car formals)) (loop (cdr formals))))))))
                 methods))
           (method-names (apply append (map (lambda (method) (append " " (symbol->string (car method)))) methods)))
           (description (append "--- Standard Class ---\n"
                                "Name: " (symbol->string name) "\n"
                                "Description: " (if (and (pair? (cddr class)) (string? (caddr class))) (caddr class) "") "\n"
                                "Functions:" method-names "\n"
                                "-------------------------"))
           (err '(error 'method-error "Method not recognized: ~S" func))
           (common `(((*name*) ',name) ((*methods*) ',descriptors) ((*class*) ',class)))
           (prep
            (lambda (method)
              (let* ((direct
                      `(lambda args
                         (let ((state-before state))
                           (catch #t
                             (lambda ()
                               (apply ,(cadr method) (cons self args)))
                             (lambda error-args
                               (set! state state-before)
                               (apply throw error-args))))))
                     (shared? (and (eq? name 'standard)
                                   (eq? (car method) 'serialize))))
                (if (not shared?)
                    `(((,(car method)) ,direct))
                    `(((,(car method))
                       (lambda args
                         (let* ((args
                                 (if (and (pair? args) (pair? (cdr args)) (cadr args) (null? (cddr args)))
                                     (let ((node (car args))
                                           (loader (sync-cons
                                                    (expression->byte-vector `(lambda (ignored) ,(cadr args)))
                                                    (sync-null))))
                                       (list (sync-let ((proof-node node) (proof-loader loader))
                                               (car (sync-slice proof-node (sync-eval proof-loader))))))
                                     args))
                                (payload
                                 (let loop ((in args) (ls '()) (expr '())
                                            (nodes (sync-null)))
                                   (cond
                                    ((null? in)
                                     (sync-cons
                                      (expression->byte-vector (cons ls expr))
                                      nodes))
                                    ((sync-node? (car in))
                                     (loop (cdr in) '() (cons ls expr)
                                           (sync-cons (car in) nodes)))
                                    (else
                                     (loop (cdr in) (cons (car in) ls)
                                           expr nodes)))))
                                (boundary
                                 (sync-let ((state state) (payload payload))
                                   (let* ((args
                                           (let loop
                                               ((expr
                                                 (byte-vector->expression
                                                  (sync-car payload)))
                                                (nodes (sync-cdr payload))
                                                (out '()))
                                             (if (null? (cdr expr))
                                                 (append (reverse (car expr)) out)
                                                 (loop
                                                  (cdr expr) (sync-cdr nodes)
                                                  (append
                                                   (cons (sync-car nodes)
                                                         (reverse (car expr)))
                                                   out)))))
                                          (portable (sync-eval state))
                                          (result
                                           (apply (portable '~direct-serialize) args)))
                                     (list (portable) result)))))
                           (set! state (car boundary))
                           (cadr boundary))))
                      ((~direct-serialize) ,direct))))))
           (get '(lambda (node path)
                   (let loop ((node node) (path path))
                     (if (null? path) node
                         (if (zero? (car path))
                             (loop (sync-car node) (cdr path))
                             (loop (sync-cdr node) (cdr path)))))))
           (set '(lambda*
                  (arg-1 arg-2)
                  (set! state
                        (let loop ((node (self)) (path (if arg-2 arg-1 '())))
                          (if (null? path) (if arg-2 arg-2 arg-1)
                              (let ((node (if (sync-pair? node) node (sync-cons (sync-null) (sync-null)))))
                                (if (zero? (car path))
                                    (sync-cons (loop (sync-car node) (cdr path)) (sync-cdr node))
                                    (sync-cons (sync-car node) (loop (sync-cdr node) (cdr path)))))))) #t))
           (outer `(lambda (state)
                     (letrec*
                         ((self
                           (lambda* (func)
                             ,description
                             (set! (setter self) ,set)
                             (cond ((not func) state)
                                   ((list? func) (,get state func))
                                   (else (case func
                                           ,@common
                                           ,@(apply append (map prep methods))
                                           (else ,err)))))))
                       self))))
      (sync-cons (expression->byte-vector outer) (sync-null))))

  (define-method (init self class (arguments '()))
    ;; Build a node and run its optional initializer with an explicit argument list.
    (if (not (list? arguments)) (error 'class-error "Initializer arguments must be a list"))
    (let ((node ((self 'make) class)))
      (if (not (let loop ((body (cddr class)))
                 (cond ((null? body) #f)
                       ((string? (car body)) (loop (cdr body)))
                       ((eq? (caadar body) '*init*) #t)
                       (else (loop (cdr body))))))
          node
          (let ((payload
                 (let loop ((in arguments) (ls '()) (expr '())
                            (nodes (sync-null)))
                   (cond
                    ((null? in)
                     (sync-cons (expression->byte-vector (cons ls expr)) nodes))
                    ((sync-node? (car in))
                     (loop (cdr in) '() (cons ls expr)
                           (sync-cons (car in) nodes)))
                    (else
                     (loop (cdr in) (cons (car in) ls) expr nodes))))))
            (sync-let ((node node) (payload payload))
              (let* ((init
                      (let loop
                          ((expr
                            (byte-vector->expression (sync-car payload)))
                           (nodes (sync-cdr payload))
                           (out '()))
                        (if (null? (cdr expr))
                            (append (reverse (car expr)) out)
                            (loop
                             (cdr expr) (sync-cdr nodes)
                             (append
                              (cons (sync-car nodes) (reverse (car expr)))
                              out)))))
                     (object (sync-eval node)))
                (apply (object '*init*) init)
                (object)))))))

  (define-method (serialize self node query)
    ;; Serialize node with a traversal query into compact form.
    (if query (error 'serialization-error "Query must be selected at the shared boundary")
        (let ((seen '()) (definitions '()) (ids '()) (next-id 0))
          (letrec ((visit
                    (lambda (value)
                      (if (or (and (sync-node? value) (sync-null? value)) (member value seen)) #f
                        (begin
                        (set! seen (cons value seen))
                        (let ((entry
                               (cond ((byte-vector? value) (list 'c value))
                                     ((sync-stub? value) (list 's (sync-digest value)))
                                     ((sync-pair? value)
                                      (let ((left (sync-car value)) (right (sync-cdr value)))
                                        (visit left)
                                        (visit right)
                                        (list 'p left right)))
                                     (else (error 'serialization-error "Invalid proof node")))))
                          (set! definitions (cons (cons value entry) definitions)))))))
                   (id (lambda (value)
                         (cond ((and (sync-node? value) (sync-null? value)) 'n-0)
                               ((assoc value ids) => cdr)
                               (else (set! next-id (+ next-id 1))
                                     (let ((name (string->symbol (append "n-" (number->string next-id)))))
                                       (set! ids (cons (cons value name) ids))
                                       name))))))
            (visit node)
            (let loop ((entries definitions) (result '()))
              (if (null? entries) (reverse result)
                  (let* ((entry (car entries))
                         (name (id (car entry)))
                         (value (cdr entry))
                         (data (if (eq? (car value) 'p)
                                   (let* ((left (id (cadr value))) (right (id (caddr value))))
                                     (list 'p left right))
                                   value)))
                    (loop (cdr entries) (cons (list name data) result)))))))))

  (define-method (deserialize self serialization)
    ;; Strictly deserialize sync-node data without evaluating input as Scheme.
    (let ((definitions '())
          (nodes '())
          (visiting '())
          (fail (lambda (message) (error 'serialization-error message))))
      (if (not (list? serialization)) (fail "Serialization must be a list"))
      (if (null? serialization) (sync-null)
          (begin
            (for-each
             (lambda (entry)
               (if (not (and (list? entry) (= (length entry) 2) (symbol? (car entry))
                            (not (eq? 'n-0 (car entry))) (not (assq (car entry) definitions))))
                 (fail "Malformed or duplicate serialization entry"))
               (if (not (pair? (cadr entry))) (fail "Unknown serialization entry type"))
               (set! definitions (cons entry definitions)))
             serialization)
            (letrec ((resolve
                      (lambda (id)
                        (cond ((eq? id 'n-0) (sync-null))
                              ((not (symbol? id)) (fail "Serialization contains an invalid node reference"))
                              ((assq id nodes) => cdr)
                              ((memq id visiting) (fail "Serialization contains a cyclic node reference"))
                              (else
                               (let ((entry (assq id definitions)))
                                 (if (not entry) (fail "Serialization contains an unresolved node reference"))
                                 (let ((value (cadr entry)))
                                   (if (not (list? value)) (fail "Unknown serialization entry type"))
                                   (set! visiting (cons id visiting))
                                   (let ((node
                                        (case (car value)
                                          ((c) (if (not (and (= (length value) 2) (byte-vector? (cadr value))))
                                                 (fail "Serialized constant is malformed"))
                                               (cadr value))
                                          ((s) (if (not (and (= (length value) 2) (byte-vector? (cadr value))))
                                                 (fail "Serialized stub is malformed"))
                                               (sync-stub (cadr value)))
                                          ((p) (if (not (= (length value) 3)) (fail "Serialized pair is malformed"))
                                               (let* ((left (resolve (cadr value))) (right (resolve (caddr value))))
                                                 (sync-cons left right)))
                                          (else (fail "Unknown serialization entry type")))))
                                     (set! nodes (cons (cons id node) nodes))
                                     (set! visiting (cdr visiting))
                                     node))))))))
              (let ((root (resolve 'n-1)))
                (for-each (lambda (entry) (resolve (car entry))) serialization)
                root)))))))))
  (lambda* (operation (target class) (node '()))
    (case operation
      ((class) class)
      ((make)
       (let ((method (caddr class)))
         ((eval `(lambda* ,(cddadr method) ,@(cddr method))) target)))
      ((init)
       (let* ((trusted
               (let ((method (caddr class)))
         ((eval `(lambda* ,(cddadr method) ,@(cddr method))) target)))
              (dispatch (sync-eval trusted)))
         (if (not (list? node)) (error 'class-error "Initializer arguments must be a list"))
         (if (assq '*init* (dispatch '*methods*)) (apply (dispatch '*init*) node))
         (dispatch)))
      ((local)
       (if (not (sync-pair? node))
           (error 'object-error "Installed object state must be a sync pair"))
       (let ((trusted
              (let ((method (caddr class)))
         ((eval `(lambda* ,(cddadr method) ,@(cddr method))) target))))
         (sync-eval (sync-cons (sync-car trusted) (sync-cdr node)))))
      (else (error 'method-error "Standard module operation not recognized")))))
