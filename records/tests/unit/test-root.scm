(lambda (root-src)
  (let* ((render (lambda (x)
                   (catch #t
                          (lambda () (object->string x))
                          (lambda args "<unprintable>"))))
         (trunc (lambda (x y) (if (< (length x) y) x (append (substring x 0 y) " ..."))))
         (trace (lambda () (stacktrace 20 120 180 120 #f)))
         (test (lambda (x)
                 (catch #t
                        (lambda ()
                          (let ((expected (cadr x))
                                (result (sync-call (car x) #t))
                                (condition (cond ((null? (cdr x)) '(lambda (x) #t))
                                                 ((and (pair? (cadr x)) (eq? (caadr x) 'lambda))
                                                  (cadr x))
                                                 (else `(lambda (result) (equal? result ,(cadr x)))))))
                            (if ((eval condition) result) #t
                                (error 'assertion-failure
                                       (append "Query [" (trunc (render (car x)) 256)
                                               "] returned [" (trunc (render result) 256)
                                               "] which failed assertion [" (render condition)
                                               "]\n[Stacktrace\n" (trace) "]")))))
                        (lambda args
                          (error 'assertion-failure
                                 (append "Query [" (trunc (render (car x)) 256)
                                         "] errored [" (trunc (render args) 256)
                                         "]\n[Stacktrace\n" (trace) "]"))))))
         (return (lambda (x) (append "Success (" (object->string (length x)) " checks)"))))
    (return
     (map test
          `(((sync-call '(,root-src "pass" #t) #t) "Installed root module")
            (((root 'set!) '(a b) 2) #t)
            (((root 'set!) '(a c d) 4) #t)
            (((root 'set!) '(a c* d) 4) #t)
            (((root 'get) '(a c d)) 4)
            (((root 'set!) '(a e f) 9) #t)
            (((root 'set!) '(a e g) 10) #t)

            ;; delete
            (((root 'delete!) '(a e f)) #t)
            (((root 'delete!) '(a e)) #t)

            ;; Directory procedures are invoked inside the request.
            ((procedure? ((root 'get) '(a))) #t)
            ((((root 'get) '(a))) '(c* c b))
            (((root 'set!) '(literal) '(nothing)) #t)
            (((root 'get) '(literal)) '(nothing))
            (((root 'set!) '(literal) #f) #t)
            (((root 'get) '(literal)) #f)
            (((root 'delete!) '(literal)) #t)
            (((root 'get) '(literal))
             (lambda (result) (and (pair? result) (eq? (car result) 'error))))
            (((root 'get) '(a b)) 2)
            (((root 'get) '(a c d)) 4)
            (((root 'get) '(a c* d)) 4)

            ;; equality
            (((root 'equal?) '(a b) '(a c)) #f)
            (((root 'equal?) '(a c) '(a c*)) #t)

            ;; copying
            (((root 'copy!) '(a) '(a*)) #t)
            (((root 'get) '(a* c d)) 4)
            ;; Preserve the existing copy behavior for an absent source.
            (((root 'set!) '(copy-target) 'old) #t)
            (((root 'copy!) '(missing) '(copy-target)) #t)
            (((root 'get) '(copy-target))
             (lambda (result) (and (pair? result) (eq? (car result) 'error))))
            ((((root 'get) '())) (lambda (result) (not (memq 'copy-target result))))

            ;; Root remains a path map: scalar writes and scalar copies cannot
            ;; replace the complete directory at the empty path.
            (((root 'set!) '() 'scalar)
             (lambda (result) (and (pair? result) (eq? (car result) 'error))))
            (((root 'copy!) '(a b) '())
             (lambda (result) (and (pair? result) (eq? (car result) 'error))))
            (((root 'get) '(a b)) 2)
            (((root 'set!) '(a fn) (lambda (x) x))
             (lambda (x) (and (list? x) (eq? (car x) 'error))))
            (((root 'set!) '(a mac) (macro (x) x))
             (lambda (x) (and (list? x) (eq? (car x) 'error))))

            ;; objects
            (((root 'set!) '(b) (sync-cons #u(0) #u(1))) #t)
            (((root 'set!) '(b*) (sync-cut (sync-cons #u(0) #u(1)))) #t)

            ;; equivalency
            (((root 'equal?) '(b) '(b*)) #f)
            (((root 'equivalent?) '(b) '(b*)) #t)

            ;; Rotation does not require an installed hook.
            ((*set-secret* "wrong" "next")
             (lambda (result) (and (pair? result) (eq? (car result) 'error))))
            ((*set-secret* "pass" "next") #t)
            ((*call* "pass" (lambda (root) #t))
             (lambda (result) (and (pair? result) (eq? (car result) 'error))))
            ((*call* "next" (lambda (root) ((root 'get) '(a b)))) 2)
            ((*call* "next" (lambda (root) ((root 'delete!) '()))) #t)
            ((*call* "next" (lambda (root) (((root 'get) '())))) '()))))))
