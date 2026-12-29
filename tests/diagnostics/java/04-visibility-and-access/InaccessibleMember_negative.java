//! tests: J04001 private-member-from-nested-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5c41c3bfc60ba007
class Outer {
    private int secret;
    static class Nested { int f(Outer o) { return o.secret; } }
}
