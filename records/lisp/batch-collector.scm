(define-class (batch-collector)
  (define-method (collect self . arguments)
    ;; Control has already evaluated and authorized each named argument.
    (let loop ((remaining arguments) (results '()))
      (if (null? remaining)
          (reverse results)
          (loop (cddr remaining) (cons (cadr remaining) results))))))
