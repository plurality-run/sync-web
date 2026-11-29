(define-class (routes)
  (define-method (*init* self)
    (set! (self '(1)) (expression->byte-vector '())))

  (define-method (route self principal (steps (let ((route ((self '~route) principal))) (set! self #f) route)))
    (if (not self) steps
        (let ((route ((self '~route) principal)))
          (and route ((self '~indexed-route) route steps)))))

  (define-method (principal self route)
    (if (and (pair? route) (integer? (car route)))
        (let* ((parts ((self '~split-indexed-route) route))
               (principal ((self '~principal) (car parts))))
          (and principal (list principal (cadr parts))))
        ((self '~principal) route)))

  (define-method (principals self)
    (map car ((self 'principal-routes))))

  (define-method (routes self)
    (map cadr ((self 'principal-routes))))

  (define-method (principal-routes self)
    (map (lambda (row) (list (string->symbol (car row)) (cadr row)))
         (byte-vector->expression (self '(1)))))

  (define-method (add! self principal route)
    ((self '~update!) 'add! principal route))

  (define-method (remove! self principal route)
    ((self '~update!) 'remove! principal route))

  (define-method (reroute! self principal route)
    ((self '~update!) 'reroute! principal route))

  (define-method (~check-principal self principal)
    (if (not (symbol? principal))
        (error 'route-error "Expected a symbol principal: ~S" principal)))

  (define-method (~check-route self route)
    (if (not (and (pair? route) (proper-list? route)))
        (error 'route-error "Expected an ordered list of endpoint URLs: ~S" route))
    (for-each
     (lambda (url)
       (let ((start (and (string? url)
                         (cond ((and (> (length url) 7) (string=? (substring url 0 7) "http://")) 7)
                               ((and (> (length url) 8) (string=? (substring url 0 8) "https://")) 8)
                               (else #f)))))
         (if (not (and start (not (equal? (string-ref url start) #\/))
                       (let loop ((i start))
                         (or (= i (length url))
                             (and (not (member (string-ref url i) '(#\? #\# #\space #\tab #\newline #\return)))
                                  (loop (+ i 1)))))))
             (error 'route-error "Invalid HTTP(S) endpoint URL: ~S" url))))
     route))

  (define-method (~route self principal)
    ((self '~check-principal) principal)
    (let ((row ((self '~find-binding) ((self 'principal-routes)) car principal)))
      (and row (cadr row))))

  (define-method (~principal self route)
    ((self '~check-route) route)
    (let ((row ((self '~find-binding) ((self 'principal-routes)) cadr route)))
      (and row (car row))))

  (define-method (~update! self operation principal route)
    ((self '~check-principal) principal)
    ((self '~check-route) route)
    (let ((result ((self '~change-binding) ((self 'principal-routes)) operation principal route)))
      (case (car result)
        ;; Persist names as strings so symbol spelling never depends on reader syntax.
        ((changed)
         (set! (self '(1))
               (expression->byte-vector
                (map (lambda (row) (list (symbol->string (car row)) (cadr row))) (cadr result)))))
        ((unchanged) #t)
        (else (error 'route-error "Cannot ~S Routes binding (~S): ~S ~S"
                     operation (car result) principal route)))))

  (define-method (~indexed-route self route steps)
    (if (not (and (proper-list? steps) (<= (length steps) (+ (length route) 1))))
        (error 'route-error "Invalid route steps: ~S" steps))
    (let loop ((urls route) (steps steps))
      (let ((step (if (null? steps) -1 (car steps))))
        (if (not (integer? step))
            (error 'route-error "Invalid route step: ~S" step))
        (cons step (if (null? urls) '()
                       (cons (car urls)
                             (loop (cdr urls) (if (null? steps) '() (cdr steps)))))))))

  (define-method (~split-indexed-route self route)
    (if (not (proper-list? route))
        (error 'route-error "Invalid indexed route: ~S" route))
    (let loop ((rest route) (urls '()) (steps '()))
      (if (not (and (pair? rest) (integer? (car rest))))
          (error 'route-error "Invalid indexed route: ~S" route))
      (let ((steps (cons (car rest) steps)))
        (if (null? (cdr rest))
            (list (reverse urls)
                  (let trim ((steps steps))
                    (if (and (pair? steps) (= (car steps) -1))
                        (trim (cdr steps))
                        (reverse steps))))
            (loop (cddr rest) (cons (cadr rest) urls) steps)))))

  ;; Each row is (principal route); one replacement updates both lookups.
  (define-method (~find-binding self bindings field key)
    (let loop ((bindings bindings))
      (cond ((null? bindings) #f)
            ((equal? (field (car bindings)) key) (car bindings))
            (else (loop (cdr bindings))))))

  (define-method (~replace-binding self bindings old replacement)
    (let loop ((bindings bindings))
      (cond ((null? bindings) (if replacement (list replacement) '()))
            ((equal? (car bindings) old)
             (if replacement (cons replacement (cdr bindings)) (cdr bindings)))
            (else (cons (car bindings) (loop (cdr bindings)))))))

  ;; Return an internal outcome and the prospective binding table.
  (define-method (~change-binding self bindings operation principal route)
    (let ((by-principal ((self '~find-binding) bindings car principal))
          (by-route ((self '~find-binding) bindings cadr route)))
      (case operation
        ((add!)
         (if (or by-principal by-route) (list 'collision bindings)
             (list 'changed ((self '~replace-binding) bindings #f (list principal route)))))
        ((remove!)
         (cond ((and (not by-principal) (not by-route)) (list 'unchanged bindings))
               ((and by-principal (equal? by-principal by-route))
                (list 'changed ((self '~replace-binding) bindings by-principal #f)))
               (else (list 'mismatch bindings))))
        ((reroute!)
         (cond ((not by-principal) (list 'mismatch bindings))
               ((equal? by-principal by-route) (list 'unchanged bindings))
               (by-route (list 'collision bindings))
               (else (list 'changed ((self '~replace-binding) bindings by-principal
                                     (list principal route))))))))))
