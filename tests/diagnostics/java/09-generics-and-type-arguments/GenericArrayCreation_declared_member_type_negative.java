//! tests: J09006 declared-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=188b2e724dbb756d
// A member type a class declares shadows its type variable of that name.
class Declares<T> {
    static class T {}

    Object own() {
        return new T[3];
    }
}

class Holder {
    static class T {}
}

class Qualifies<T> {
    Object[] array = new Holder.T[1];
}
