//! tests: J09018 constructor-type-arguments-of-a-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=184b07992573dca4
class Factory {
    static class Part {
        <T> Part(T seed) {
        }
    }

    Object part = new <String> Part("seed");
    Object anonymous = new <String> Part("seed") {
    };
    Object[] slots = new Object[3];
}
