//! tests: J09001 type-selected-through-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6064062138aa6e48
// Outside its own class's supertype clause a type variable selects the
// member type from its bound: in another type parameter's bound, a nested
// class's header, a method's type parameter and a member's signature.
class Base<X> {}
class Bound { static class Q {} }
class First<T extends Bound, U extends T.Q> {}
class Second { <T extends Bound> void m(T.Q x) {} }
class Third<T extends Bound> { class Inner extends Base<T.Q> {} }
class Fourth<T extends Bound> { <U extends T.Q> void m() {} }
class Fifth<T extends Bound> { T.Q field; }
