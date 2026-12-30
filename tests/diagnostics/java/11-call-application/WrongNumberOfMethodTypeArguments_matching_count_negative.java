//! tests: J11007 type-argument-count-matches
//! expect: none
//! verdict: javac 27.0.1.1 accept h=86b51c7ac6d8dc60
class Generic {
    static <T> T one(T value) { return value; }

    static String plain(String value) { return value; }

    void use() {
        String s = Generic.<String>one("a");
        String t = Generic.<Integer>plain("b");
    }
}
