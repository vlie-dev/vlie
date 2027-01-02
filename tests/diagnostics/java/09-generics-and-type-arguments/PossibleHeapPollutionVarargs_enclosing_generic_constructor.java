//! tests: J09015 enclosing-generic-constructor
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=f57d4143d42759cd compiler.warn.unchecked.varargs.non.reifiable.type@7:28
class Outer {
    <T> Outer() {
        class Local {
            void take(T... xs) {}
            //~^ J09015 enclosing-generic-constructor
        }
    }
}
