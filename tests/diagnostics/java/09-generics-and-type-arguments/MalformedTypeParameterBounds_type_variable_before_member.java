//! tests: J09009 type-variable-before-member
//! verdict: javac 27.0.1.1 reject h=3c240b3d8bb77e55 compiler.err.type.var.may.not.be.followed.by.other.bounds@10:20 compiler.err.type.var.may.not.be.followed.by.other.bounds@18:36 compiler.err.type.var.may.not.be.followed.by.other.bounds@23:34
interface Marker {}

class Holder {
    static class T {}
}

class Inherits<T> extends Holder {
    <U extends T & Marker> void method() {}
//             ^^^^^^^^^^ J09009 type-variable-before-member
}

class Outer<T> {
    static class T {}

    class Middle {
        class Nested<U extends T & Marker> {}
//                             ^^^^^^^^^^ J09009 type-variable-before-member
    }
}

class OwnHeader<T, U extends T & Marker> {
//                           ^^^^^^^^^^ J09009 type-variable-before-member
    static class T {}
}
