//! verdict: javac 27.0.1.1 reject h=5f97e5c682011fce compiler.err.unreachable.stmt@9:9 compiler.err.unreachable.stmt@15:9
// `==` and `!=` of two constant strings are constant expressions (JLS 15.29),
// so a loop on one that is `true` never ends.
class StringComparison {
    static final String NAME = "a";

    void equal() {
        while (NAME + "b" == "ab") {}
        use();
//      ^^^^^^ J20001 statement-after-constant-string-comparison
    }

    void different() {
        while (NAME != "b") {}
        use();
//      ^^^^^^ J20001 statement-after-constant-string-comparison
    }

    int neverReturns() {
        while ("a" == "a") {}
    }

    void falseComparison() {
        do {} while (NAME == "b");
        use();
    }

    void notConstant(String other) {
        while (other == "a") {}
        use();
    }

    void use() {}
}
