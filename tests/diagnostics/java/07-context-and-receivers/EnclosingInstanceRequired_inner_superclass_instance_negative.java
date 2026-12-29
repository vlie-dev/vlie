//! tests: J07002 inner-superclass-with-enclosing-instance
//! tests: J07015 inner-superclass-from-inner-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bbf14c2b12843e3b
class Base {
    class Nested { }
}

class Sub extends Base {
    class Part extends Base.Nested { }
    Object part = new Base.Nested() { };
}

class Explicit extends Base.Nested {
    Explicit(Base base) { base.super(); }
    Explicit() { this(new Base()); }
}
