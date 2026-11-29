// Tests that need an executable record install their loader explicitly.
pub(crate) const EVAL_RECORD: &str = "(sync-cons (expression->byte-vector '(lambda (*sync-state*) (lambda (query) (let ((result (eval query))) (list *sync-state* result))))) (sync-null))";
