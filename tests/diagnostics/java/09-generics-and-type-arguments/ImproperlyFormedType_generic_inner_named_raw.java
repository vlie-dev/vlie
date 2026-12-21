//! tests: J09008 generic-inner-named-raw
//! verdict: javac 25.0.5 reject h=b73eca8162cdb01b compiler.err.improperly.formed.type.param.missing@9:25
class Shapes {
    class Outer<S> {
        class Inner<T> { }
    }

    Object run() {
        return (Outer<?>.Inner) null;
//~^ J09008 generic-inner-named-raw
    }
}
