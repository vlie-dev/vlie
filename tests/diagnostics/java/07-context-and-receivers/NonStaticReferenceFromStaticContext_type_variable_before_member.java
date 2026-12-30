//! tests: J07001 type-variable-before-member
//! verdict: javac 27.0.1.1 reject h=f35fdf80c2a07487 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@8:24 compiler.err.non-static.cant.be.ref(-,kindname.type.variable)@16:42
class Holder {
    static class T {}
}

class Inherits<T> extends Holder {
    static void method(T value) {}
//                     ^ J07001 type-variable-before-member
}

class Outer<T> {
    static class T {}

    class Middle {
        sealed interface Permits permits T {}
//                                       ^ J07001 type-variable-before-member
    }
}
