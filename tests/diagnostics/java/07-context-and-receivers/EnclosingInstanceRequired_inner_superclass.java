//! verdict: javac 27.0.1.1 reject h=1d19be8189a6c96c compiler.err.encl.class.required@6:1 compiler.err.encl.class.required@10:23 compiler.err.encl.class.required@15:19
class Base {
    class Nested { }
}

class Plain extends Base.Nested { }
//~^ J07002 inner-superclass-without-enclosing-instance

class WithConstructor extends Base.Nested {
    WithConstructor() { }
//~^ J07002 inner-superclass-explicit-constructor
}

class Unrelated {
    Object part = new Base.Nested() { };
//~^ J07002 inner-class-created-without-enclosing-instance
}
