//! tests: J08031 declared-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=86716b99b0383cd2
// A member type a class declares shadows its type variable of that name.
class Declares<T> {
    static class T<X> {}

    void own(T<String> value) {}
}

class Local {
    <T> void m() {
        class T<X> {}
        T<String> value = null;
    }
}
