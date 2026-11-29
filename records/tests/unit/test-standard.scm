(lambda (assertions-src standard-src)

  (eval assertions-src)

  (define standard-class ((eval standard-src) 'class))
  (define standard-module (eval standard-src))
  (define standard-portable
    (standard-module 'local (standard-module 'class) (standard-module 'make)))
  (define* (standard (operation #f))
    (case operation
      ((make) (lambda (class) (standard-module 'make class)))
      ((init) (lambda (class . args) (standard-module 'init class args)))
      ((local) (lambda (class node) (standard-module 'local class node)))
      (else (if operation (standard-portable operation) (standard-portable)))))

  (assert (standard) (lambda (x) (sync-node? x)))

  (define foo-cls
    '(define-class (foo)
       (define-method (add self x) (+ x 1))
       (define-method (fact self x (result 1))
         (if (< x 1) result
             ((self 'fact) (- x 1) (* result x))))
       (define-method (state-get self)
         (byte-vector->expression (sync-cdr (self))))
       (define-method (state-set! self x)
         (set! (self) (sync-cons (sync-car (self))
                                 (expression->byte-vector x))))
       (define-method (fail-after-set! self x)
         ((self 'state-set!) x)
         (error 'expected-error "Failure after mutation"))))

  (define foo-obj (assert ((standard 'make) foo-cls) sync-node?))
  (define foo (sync-eval foo-obj))

  (assert ((foo 'add) 1) 2)

  (assert ((foo 'fact) 4) (* 4 3 2 1))

  (assert ((foo 'state-set!) "hello, world!") #t)

  (assert ((foo 'state-get)) "hello, world!")

  ;; Trusted local wrappers preserve the portable object/state protocol while
  ;; dispatching ordinary Scheme values directly.
  (let* ((node ((standard 'make) foo-cls))
         (portable (sync-eval node))
         (local ((standard 'local) foo-cls node)))
    (assert (local) sync-node?)
    (assert (local '*methods*) (portable '*methods*))
    (assert ((local 'add) 1) ((portable 'add) 1))
    (assert ((local 'fact) 4) ((portable 'fact) 4))
    (assert ((local 'state-set!) '(ordinary local value)) #t)
    (assert ((portable 'state-set!) '(ordinary local value)) #t)
    (assert (sync-digest (local)) (sync-digest (portable)))
    (assert (catch #t
                   (lambda () ((local 'fail-after-set!) 'changed) #f)
                   (lambda args #t))
            #t)
    (assert ((local 'state-get)) '(ordinary local value))
    (assert (catch #t
                   (lambda () ((portable 'fail-after-set!) 'changed) #f)
                   (lambda args #t))
            #t)
    (assert ((portable 'state-get)) '(ordinary local value))
    (assert ((local 'state-set!) '(second local value)) #t)
    (assert ((local 'state-get)) '(second local value)))

  (let* ((class
          '(define-class (local-only)
             (define-method (apply-procedure self proc value) (proc value))
             (define-method (return-procedure self value)
               (lambda (other) (+ value other)))))
         (node ((standard 'make) class))
         (local ((standard 'local) class node))
         (portable (sync-eval node)))
    (assert ((local 'apply-procedure) (lambda (x) (+ x 2)) 3) 5)
    (assert (((local 'return-procedure) 4) 5) 9)
    ;; Direct loading exposes raw mechanics for trusted callers; it does not
    ;; authorize host code to execute shared objects outside sync-let.
    (assert ((portable 'apply-procedure) (lambda (x) x) 1) 1)
    (assert (catch #t
                   (lambda ()
                     (sync-let ((node node) (proc (lambda (x) x)))
                       (((sync-eval node) 'apply-procedure) proc 1))
                     #f)
                   (lambda args #t))
            #t))

  (let* ((local-standard standard)
         (query '(lambda (node)
                   (let ((object (sync-eval node)))
                     ((object 'state-set!) 5)
                     ((object 'state-get)))))
         (serialized ((local-standard 'serialize) foo-obj query))
         (deserialized ((local-standard 'deserialize) serialized))
         (reordered ((local-standard 'deserialize) (reverse serialized)))
         (secret-value 'interface-lexical-capability)
         (custom
          (sync-cons
           (expression->byte-vector
            '(lambda (state)
               (lambda* (arg)
                 (cond ((not arg) state)
                       ((eq? arg 'get) (lambda (key) secret-value))
                       (else (error 'method-error "Method not recognized: ~S" arg))))))
           (sync-null)))
         (custom-copy
          ((local-standard 'deserialize)
           ((local-standard 'serialize) custom #f))))
    (assert (catch #t
                   (lambda ()
                     ((local-standard 'serialize) foo-obj (lambda (node) node))
                     #f)
                   (lambda args #t))
            #t)
    ;; Child/custom object code runs inside the shared computation boundary
    ;; and cannot resolve lexical capabilities from trusted Interface code.
    (assert (catch #t
                   (lambda () (sync-let ((node custom)) (((sync-eval node) 'get) 'value)) #f)
                   (lambda args #t))
            #t)
    (assert (catch #t
                   (lambda () (sync-let ((node custom-copy)) (((sync-eval node) 'get) 'value)) #f)
                   (lambda args #t))
            #t)
    (assert ((eval query) deserialized) 5)
    ;; JSON objects do not preserve the serializer's dependency order.
    (assert ((eval query) reordered) 5))

  (assert (catch #t
                 (lambda ()
                   ((standard 'deserialize)
                    '((n-1 (c (begin (error 'executed "untrusted code ran"))))))
                   'no-error)
                 (lambda args (car args)))
          'serialization-error)
  (assert (catch #t
                 (lambda () ((standard 'deserialize) '((n-1 (missing n-0)))) 'no-error)
                 (lambda args (car args)))
          'serialization-error)
  (assert (catch #t
                 (lambda ()
                   ((standard 'deserialize) '((n-1 (p n-2 n-0)) (n-2 (p n-1 n-0))))
                   'no-error)
                 (lambda args (car args)))
          'serialization-error)

  (let* ((left (sync-cons #u(1) (sync-cut #u(2))))
         (right (sync-cons (sync-cut #u(1)) #u(2)))
         (original (sync-cons left right))
         (copy ((standard 'deserialize) ((standard 'serialize) original))))
    (assert (sync-digest left) (sync-digest right))
    (assert (sync-digest copy) (sync-digest original))
    (assert (sync-car (sync-car copy)) #u(1))
    (assert (sync-stub? (sync-cdr (sync-car copy))) #t)
    (assert (sync-stub? (sync-car (sync-cdr copy))) #t)
    (assert (sync-cdr (sync-cdr copy)) #u(2)))

  (let ((changing
         '(define-class (changing)
            (define-method (*init* self x (y 'default) . rest)
              (set! (self '(1)) (expression->byte-vector (list x y rest)))
              'ignored)
            (define-method (value self)
              (byte-vector->expression (self '(1))))
            (define-method (describe-only self (x (error 'unused-default "Do not evaluate")) :rest tail)
              (error 'unused-body "Do not evaluate"))))
        (absent '(define-class (absent)))
        (noop '(define-class (noop) (define-method (*init* self) 'ignored)))
        (failing '(define-class (failing)
                    (define-method (*init* self)
                      (set! (self '(1)) #u(1))
                      (error 'expected-error "Initializer failed")))))
    (for-each
     (lambda (constructors)
       (let* ((make (car constructors))
              (init (cadr constructors))
              (node (assert (make changing) sync-node?))
              (shell (assert (sync-eval node) procedure?)))
         (assert (shell) node)
         (assert (sync-cdr (shell)) sync-null?)
         (assert (shell '*methods*)
                 '((*init* (required x) (optional y) (rest rest))
                   (value) (describe-only (optional x) (rest tail))))
         (assert (init absent) (make absent))
         (assert (init absent '()) (make absent))
         (assert (init noop) (make noop))
         (assert (init noop '()) (make noop))
         (assert (((sync-eval (assert (init changing '(a b c d)) sync-node?)) 'value)) '(a b (c d)))
         (assert (((sync-eval (init changing '(a))) 'value)) '(a default ()))
         (assert (catch #t (lambda () (init failing) 'no-error) (lambda args (car args))) 'expected-error)
         (assert (catch #t (lambda () (init absent #f) 'no-error) (lambda args (car args))) 'class-error)))
     (list (list (lambda (class) (standard-module 'make class))
                 (lambda (class . args) (apply standard-module 'init class args)))
           (list (standard-portable 'make) (standard-portable 'init)))))

  (let* ((class '(define-class (mixed)
                   (define-method (*init* self before node after)
                     (set! (self '(1))
                           (sync-cons (expression->byte-vector (list before after)) node)))))
         (argument (sync-cons #u(1) (sync-cut #u(2))))
         (node ((standard-portable 'init) class (list 'before argument 'after)))
         (state (sync-cdr node)))
    (assert (byte-vector->expression (sync-car state)) '(before after))
    (assert (sync-cdr state) argument))

  (for-each
   (lambda (method)
     (assert (catch #t (lambda () (standard-portable method) 'present) (lambda args (car args))) 'method-error))
   '(*api* deep-get deep-set! deep-slice! deep-prune! deep-merge! deep-copy! deep-call deep-call!
     ~direct-deep-get ~direct-deep-set! ~direct-deep-slice! ~direct-deep-prune!
     ~direct-deep-merge! ~direct-deep-copy! ~direct-deep-call ~direct-deep-call!))

  (append "Success (" (object->string asserted) " checks)"))
