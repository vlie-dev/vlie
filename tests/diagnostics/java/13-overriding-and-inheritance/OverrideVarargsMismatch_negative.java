//! tests: J13017 same-parameter-form
//! expect: none
//! xlint: overrides
//! verdict: javac 27.0.1.1 accept h=2545638e974ba98a
class Base {
    void v(String... a) {}
    void w(String[] a) {}
}
class Sub extends Base {
    void v(String... a) {}
    void w(String[] a) {}
}
