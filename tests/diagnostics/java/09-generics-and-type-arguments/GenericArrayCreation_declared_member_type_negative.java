//! tests: J09006 declared-member-type
//! expect: none
//! verdict: javac 25.0.5 accept h=605d13593aa1c349
// A member type a class declares shadows its type variable of that name.
class Declares<T> {
    static class T {}

    Object own() {
        return new T[3];
    }
}
