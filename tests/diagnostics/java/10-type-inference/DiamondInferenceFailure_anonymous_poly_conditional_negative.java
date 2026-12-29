//! tests: J10001 anonymous-poly-conditional-denotable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=651e0b9e94ac423a
// Arms of one class, and a target the conditional is checked against,
// infer a type a program can write.
class AnonymousConditionalDenotable {
    static class Box<T> {
        Box(T t) {}
    }

    void make(boolean flag, Integer a, Integer b) {
        new Box<>(flag ? a : b) {};
        Box<Object> target = new Box<>(flag ? 1 : "s") {};
        new Box<>(flag ? "a" : "b") {};
    }
}
