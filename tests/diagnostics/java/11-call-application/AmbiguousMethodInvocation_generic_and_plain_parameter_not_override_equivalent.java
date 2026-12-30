//! verdict: javac 27.0.1.1 reject h=91365f1907ae48c3 compiler.err.ref.ambiguous@15:24
// `m(T)` with `T` as `String` and `m(String)` have the same parameter type for
// this receiver, so each is as specific as the other, but their declared
// signatures aren't override-equivalent (JLS 8.4.2): they are two methods, not
// one choice, and the call is ambiguous (JLS 15.12.2.5). Through a receiver
// whose `T` is `Integer`, only `m(T)` applies to an `Integer`.
class GenericAndPlainParameter {
    static class C<T> {
        void m(T t) {}

        void m(String s) {}
    }

    void use() {
        new C<String>().m("x");
//                     ^ J11006 generic-and-plain-parameter-not-override-equivalent
        new C<Integer>().m(1);
        new C<Integer>().m("x");
    }
}
