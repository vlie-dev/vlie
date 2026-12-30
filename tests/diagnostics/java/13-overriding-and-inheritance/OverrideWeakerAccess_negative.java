//! tests: J13005 same-name-other-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bcfb1d8235242f46
class Outer {
  public interface Nested {
    void m();
  }
  // Enclosing class also declares an unrelated public method named `m` with
  // a different signature — regression coverage for `class_item_of`, which
  // once resolved a nested supertype's *own* class path by only its first
  // segment, silently returning the enclosing class's item instead of the
  // nested interface's.
  public void m(int x) {}
}
class Impl implements Outer.Nested {
  // Overrides Nested.m() (implicitly public, no params), not the enclosing
  // Outer.m(int) — a different parameter list entirely — so `public` here
  // is exactly as wide as required, not weaker.
  public void m() {}
}
