//! expect: none
//! verdict: javac 25.0.5 accept h=ee225f1edc594f9a
class GenericEnclosingTypeSubstitutionIsClean {
    static class Outer<T> {
        class Inner {}
    }

    static <T> Outer<T>.Inner keep(Outer<T>.Inner value) {
        return value;
    }

    static <T> T read(Outer<T>.Inner value) {
        return null;
    }

    String test(Outer<String>.Inner value) {
        return read(keep(value));
    }
}
