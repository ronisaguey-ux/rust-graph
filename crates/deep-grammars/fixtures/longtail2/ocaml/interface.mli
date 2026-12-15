val create : int -> int -> t
val find_first :
  (elt -> bool) -> t -> elt
type status = Open | Closed
module Store : STORE
