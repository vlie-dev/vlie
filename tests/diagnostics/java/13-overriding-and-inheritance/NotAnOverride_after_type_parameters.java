//! tests: J13012 override-after-type-parameters
//! verdict: javac 27.0.1.1 reject h=b03f49208e61595c compiler.err.method.does.not.override.superclass@9:9
class Base {
    void kept() {}
}

class Derived extends Base {
    // `@Override` after the type parameters still claims an override.
    <U> @Override void invented() {}
//      ^^^^^^^^^ J13012 override-after-type-parameters
}
