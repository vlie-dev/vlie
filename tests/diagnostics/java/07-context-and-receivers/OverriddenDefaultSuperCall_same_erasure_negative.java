//! tests: J07019 same-erasure-without-subsignature
//! verdict: javac 27.0.1.1 reject h=b736149a36c3f427 compiler.err.name.clash.same.erasure.no.override@14:18
class Box<T> { }
class First { }
class Second { }

interface Parent {
    default void choose(Box<First> value) { }
}

interface Branch extends Parent { }

interface Better extends Parent {
    default void choose(Box<Second> value) { }
//~^ J13023 instance-method-same-erasure-no-override
}

class Example implements Branch, Better {
    void run(Box<First> value) {
        Branch.super.choose(value);
    }
}
