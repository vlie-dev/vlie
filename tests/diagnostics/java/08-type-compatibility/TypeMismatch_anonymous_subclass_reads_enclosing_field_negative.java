//! tests: J08001 anonymous-subclass-reads-enclosing-field
//! expect: none
//! from: checkstyle InputRequireThisAnonymousInheritedPrivate
//! verdict: javac 27.0.1.1 accept h=e34196d2852183c3
class Outer {
    int separator;

    void helper(int value) {}

    void run() {
        new Joiner() {
            void test() {
                separator = 1;
                helper(separator);
            }
        };
    }

    static class Joiner {
        private String separator;

        private void helper(String value) {}
    }
}
