//! tests: J08024 method-reference
//! expect: none
//! verdict: javac 25.0.5 accept h=a2ffd3e41b45764d
class Targets {
    interface Identity {
        <T> T apply(T t);
    }

    static <T> T same(T t) {
        return t;
    }

    Identity reference = Targets::same;
}
