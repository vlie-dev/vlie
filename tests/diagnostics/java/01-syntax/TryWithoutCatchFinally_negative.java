//! tests: J01068 resources-only
//! expect: none
//! verdict: javac 25.0.5 accept h=ec6b66a1ad250850
class Foo {
    static class Res implements AutoCloseable { public void close() {} }
    void f() { try (Res r = new Res()) { } }
}
