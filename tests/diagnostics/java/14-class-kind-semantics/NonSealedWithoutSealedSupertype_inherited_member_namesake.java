//! verdict: javac 27.0.1.1 reject h=429e8b771ed832fe compiler.err.non.sealed.with.no.sealed.supertype@7:16
class Base {
    static class Child {}
}

class Outer {
    non-sealed class Child extends Base {}
    //~^ J14023 declaration-shadowed-by-inherited-member
}
