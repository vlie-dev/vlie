//! verdict: javac 27.0.1.1 reject h=bd85e07b866c3478 compiler.err.cant.inherit.from.sealed@8:11
sealed class Parent permits Allowed {
    static class Child {}
}
final class Allowed extends Parent {}

class Outer {
    final class Child extends Parent {}
    //~^ J14016 declaration-shadowed-by-inherited-member
}
