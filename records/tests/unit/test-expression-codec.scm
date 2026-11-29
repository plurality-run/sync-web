(lambda ()
  (define checks 0)
  (define (check value)
    (if (not value) (error 'regression-failure "Expression codec check ~S" checks))
    (set! checks (+ checks 1)))
  (define apostrophe (byte-vector->expression #u(34 226 128 153 34)))
  (define samples
    (list "ASCII control"
          apostrophe
          (byte-vector->expression #u(34 99 97 102 195 169 34))
          (byte-vector->expression #u(34 228 184 173 230 150 135 34))
          (byte-vector->expression #u(34 240 159 153 130 34))
          (string-append "quote \" slash \\ " apostrophe " tail")))
  (for-each
   (lambda (text)
     (let* ((term (list 'exp text))
            (encoded (expression->byte-vector term)))
       (check (equal? (byte-vector->expression encoded) term))
       (check (equal? (expression->byte-vector (byte-vector->expression encoded)) encoded))
       (check (sync-let ((term term))
                (equal? (byte-vector->expression (expression->byte-vector term)) term)))))
   samples)
  (check (equal? (byte-vector->expression (expression->byte-vector apostrophe)) apostrophe))
  ;; An isolated byte remains escaped as before, not mistaken for UTF-8 continuation.
  (let ((raw (byte-vector->expression #u(34 128 34))))
    (check (equal? (byte-vector->expression (expression->byte-vector (list 'exp raw)))
                   (list 'exp raw))))
  (list 'expression-codec-checks checks))
