//! tests: K13018 distinct-interfaces
//! expect: none
interface Holder<T>
interface Marker

class Box : Holder<Marker>, Marker
