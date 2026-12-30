//! tests: J01105 type-name-as-case-constant
//! verdict: javac 27.0.1.1 reject h=5137ba662c31457c compiler.err.pattern.expected@6:18
class Labels {
    void sort(Object o) {
        switch (o) {
            case String: break;
//               ^^^^^^ J01105 type-name-as-case-constant
            default: break;
        }
    }
}
