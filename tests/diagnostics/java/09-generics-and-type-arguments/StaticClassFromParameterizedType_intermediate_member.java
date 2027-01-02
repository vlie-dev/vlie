//! tests: J09002 intermediate-static-member
//! verdict: javac 27.0.1.1 reject h=898cef21ebf29d31 compiler.err.cant.select.static.class.from.param.type@4:23
class Outer<T> { static class Middle { class Member {} } }
class Use { Outer<Use>.Middle.Member value; }
//~^ J09002 intermediate-static-member
