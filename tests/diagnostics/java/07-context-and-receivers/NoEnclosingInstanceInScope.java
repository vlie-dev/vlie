//! verdict: javac 27.0.1.1 reject h=c4cdf9e219cb3af0 compiler.err.no.encl.instance.of.type.in.scope@7:12
class Base {
    class Nested { }
}

class Sub extends Base {
    static class Part extends Base.Nested { }
//~^ J07015 static-nested-class-of-a-subclass-of-the-outer
}
