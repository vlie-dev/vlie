//! tests: J08024 method-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a2ffd3e41b45764d
class Targets {
    interface Identity {
        <T> T apply(T t);
    }

    static <T> T same(T t) {
        return t;
    }

    Identity reference = Targets::same;
}
