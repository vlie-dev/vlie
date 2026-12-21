//! tests: J09008 parameterized-or-plain-inner
//! expect: none
//! verdict: javac 25.0.5 accept h=d4ed06ed544932e5
class Shapes {
    class Outer<S> {
        class Inner<T> { }

        class Plain { }
    }

    Object run() {
        Object a = (Outer<?>.Inner<?>) null;
        return (Outer<String>.Plain) null;
    }
}
