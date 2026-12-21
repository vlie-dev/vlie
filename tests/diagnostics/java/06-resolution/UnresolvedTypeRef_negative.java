//! tests: J06007 known-type-and-type-parameter
//! expect: none
//! verdict: javac 25.0.5 accept h=dcf65b6d61bc243e
class Known {} class C<T> { Object f(Object o) { Object a = (Known) o; Object b = (T) o; return new Known(); } }
