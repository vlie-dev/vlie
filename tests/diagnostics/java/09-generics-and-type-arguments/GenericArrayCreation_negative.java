//! tests: J09006 unbounded-wildcard-element
//! expect: none
//! verdict: javac 27.0.1.1 accept h=819613806fe6d260
class Box<E> {}
class T {
  // JLS 4.7: an unbounded wildcard type argument is reifiable, so an array
  // of it is legal — unlike a reified type argument or a bounded wildcard.
  Object unbounded() { return new Box<?>[10]; }
  Object unboundedBuiltin() { return new Class<?>[10]; }
}
