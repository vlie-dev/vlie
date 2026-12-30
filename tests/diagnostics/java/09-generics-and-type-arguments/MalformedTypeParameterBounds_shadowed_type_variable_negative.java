//! tests: J09009 shadowed-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6438bd1ee579bc7d
// A member type of a class shadows its type variable in the class's body, and
// in the header of a class it encloses, where a type that the class inherits
// shadows it too, and a type variable of a method.
interface Marker {}

class Declares<T> {
    static class T {}

    <U extends T & Marker> void method() {}

    static class Nested<U extends T & Marker> {}
}

class Holder {
    static class T {}
}

class Inherits<T> extends Holder {
    class Nested<U extends T & Marker> {}
}

class Qualifies<T> {
    <U extends Holder.T & Marker> void method() {}
}

class Encloses {
    static class V {}

    <V> void method() {
        class Local<U extends V & Marker> {}
    }
}
