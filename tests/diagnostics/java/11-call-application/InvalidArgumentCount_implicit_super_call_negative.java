//! tests: J11001 implicit-super-call-finds-a-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3e095033cd6f4d23
// The implicit `super()` selects a superclass constructor that takes no
// argument, one that takes only a variable-arity parameter, and the
// default constructor of a superclass that declares none; `this(...)` and
// an explicit `super(...)` leave no implicit call.
class Plain {
    Plain() {}

    Plain(int count) {}
}

class Spread {
    Spread(String... names) {}
}

class Bare {}

class FromPlain extends Plain {}

class FromSpread extends Spread {
    FromSpread() {
    }
}

class FromBare extends Bare {
    FromBare() {
    }
}

class Delegating extends Plain {
    Delegating(int count) {
        super(count);
    }

    Delegating() {
        this(1);
    }
}

class Outer {
    class Inner {}

    class Sub extends Inner {
    }
}
