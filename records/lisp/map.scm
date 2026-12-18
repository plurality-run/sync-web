(define-class (map)
  ;; Two byte-vector directories: namespaces contain keys, and keys bind nodes.
  ;; A leaf is (key . value); a branch is (null . (left . right)). The
  ;; readable branch marker distinguishes a hidden key from a hidden child.

  (define-method (*init* self)
    (set! (self '(1)) (sync-null)))

  (define-method (get self namespace key)
    ;; Return the bound node/stub, #t for proven absence, or #f for unknown.
    ((self '~coordinate) key)
    (let ((directory ((self '~namespace) namespace)))
      (if (boolean? directory) directory ((self '~find) directory key))))

  (define-method (set! self namespace key value)
    ;; Bind a node, creating the namespace if necessary.
    ((self '~coordinate) key)
    (if (not (or (sync-node? value) (byte-vector? value)))
        (error 'type-error "Map bindings must be nodes"))
    (let ((directory ((self '~namespace) namespace)))
      (if (eq? directory #f) (error 'availability-error "Map namespace is unavailable"))
      (set! (self '(1))
            ((self '~edit) (self '(1)) namespace
             ((self '~edit) (if (eq? directory #t) (sync-null) directory) key value #f) #f))))

  (define-method (delete! self namespace key)
    ;; Remove a known binding and its namespace if no keys remain.
    (let ((value ((self 'get) namespace key)))
      (cond ((eq? value #t) #t)
            ((eq? value #f) (error 'availability-error "Map coordinate is unavailable"))
            (else
             (let ((directory ((self '~edit) ((self '~namespace) namespace) key (sync-null) #t)))
               (set! (self '(1)) ((self '~edit) (self '(1)) namespace directory (sync-null? directory))))))))

  (define-method (prune! self namespace key)
    ;; Cut only the payload; keep the commitment and both names.
    (let ((value ((self 'get) namespace key)))
      (cond ((eq? value #t) #t)
            ((eq? value #f) (error 'availability-error "Map coordinate is unavailable"))
            ((sync-stub? value) #t)
            (else ((self 'set!) namespace key (sync-cut value))))))

  ;; Only the optional default computes the outer inventory and clears the local receiver.
  (define-method (keys self (namespace (let ((names ((self '~names) #f #t))) (set! self #f) names)))
    ;; List visible namespaces, or visible keys in the supplied namespace.
    (car (if self ((self '~names) namespace #f) namespace)))

  (define-method (keys-complete? self (namespace (let ((names ((self '~names) #f #t))) (set! self #f) names)))
    ;; Report whether the requested name inventory is complete.
    (cadr (if self ((self '~names) namespace #f) namespace)))

  (define-method (~coordinate self name)
    (if (not (byte-vector? name))
        (error 'type-error "Map coordinates must be byte vectors: ~S" name)))

  (define-method (~bit self hash depth)
    (logand (ash (hash (ash depth -3)) (- (modulo depth 8) 7)) 1))

  (define-method (~kind self node)
    (cond ((sync-null? node) 'empty)
          ((sync-stub? node) 'unknown)
          (else
           (let ((tag (sync-car node)))
             (cond ((byte-vector? tag) 'leaf)
                   ((sync-stub? tag) 'unknown)
                   ((sync-null? tag) 'branch)
                   (else (error 'structure-error "Invalid Map directory node")))))))

  (define-method (~branch self left right)
    (sync-cons (sync-null) (sync-cons left right)))

  (define-method (~find self node key)
    (let ((hash (sync-hash key)))
      (let loop ((node node) (depth 0))
        (case ((self '~kind) node)
          ((empty) #t)
          ((unknown) #f)
          ((leaf) (if (equal? key (sync-car node)) (sync-cdr node) #t))
          ((branch)
           (let ((children (sync-cdr node)))
             (if (sync-stub? children) #f
                 (loop (if (zero? ((self '~bit) hash depth))
                           (sync-car children) (sync-cdr children))
                       (+ depth 1)))))))))

  (define-method (~split self old new old-hash new-hash depth)
    (if (equal? old-hash new-hash)
        (error 'key-error "Distinct Map coordinates have the same hash"))
    (let loop ((depth depth))
      (let ((old-bit ((self '~bit) old-hash depth))
            (new-bit ((self '~bit) new-hash depth)))
        (cond ((not (= old-bit new-bit))
               (if (zero? old-bit) ((self '~branch) old new) ((self '~branch) new old)))
              ((zero? old-bit) ((self '~branch) (loop (+ depth 1)) (sync-null)))
              (else ((self '~branch) (sync-null) (loop (+ depth 1))))))))

  (define-method (~edit self node key value remove?)
    (let ((hash (sync-hash key)))
      (let loop ((node node) (depth 0))
        (case ((self '~kind) node)
          ((unknown) (error 'availability-error "Map coordinate is unavailable"))
          ((empty) (sync-cons key value))
          ((leaf)
           (if (equal? (sync-car node) key)
               (if remove? (sync-null) (sync-cons key value))
               ((self '~split) node (sync-cons key value) (sync-hash (sync-car node)) hash depth)))
          ((branch)
           (let ((children (sync-cdr node)))
             (if (sync-stub? children)
                 (error 'availability-error "Map branch is unavailable"))
             (let* ((left? (zero? ((self '~bit) hash depth)))
                    (next (loop (if left? (sync-car children) (sync-cdr children)) (+ depth 1)))
                    (sibling (if left? (sync-cdr children) (sync-car children))))
               (cond ((and remove? (sync-null? next))
                      ;; A singleton leaf can move up; a deeper branch cannot.
                      (case ((self '~kind) sibling)
                        ((empty leaf) sibling)
                        ((unknown) (error 'availability-error "Map deletion needs the sibling shape"))
                        ((branch) (if left? ((self '~branch) next sibling) ((self '~branch) sibling next)))))
                     ((and remove? (sync-null? sibling) (eq? ((self '~kind) next) 'leaf)) next)
                     (else (if left? ((self '~branch) next sibling) ((self '~branch) sibling next)))))))))))

  (define-method (~inventory self node)
    (let loop ((node node) (names '()) (complete? #t))
      (case ((self '~kind) node)
        ((empty) (list names complete?))
        ((unknown) (list names #f))
        ((leaf) (list (cons (sync-car node) names) complete?))
        ((branch)
         (let ((children (sync-cdr node)))
           (if (sync-stub? children) (list names #f)
               (let ((left (loop (sync-car children) names complete?)))
                 (loop (sync-cdr children) (car left) (cadr left)))))))))

  (define-method (~namespace self namespace)
    ((self '~coordinate) namespace)
    ((self '~find) (self '(1)) namespace))

  (define-method (~names self namespace omitted?)
    (let ((node (if omitted? (self '(1)) ((self '~namespace) namespace))))
      (cond ((eq? node #t) '(() #t))
            ((eq? node #f) '(() #f))
            (else ((self '~inventory) node))))))
