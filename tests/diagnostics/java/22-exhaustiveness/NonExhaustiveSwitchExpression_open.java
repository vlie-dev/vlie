//! verdict: javac 25.0.5 reject h=b9373beb9dbaf274 compiler.err.not.exhaustive@4:16 compiler.err.not.exhaustive@10:16 compiler.err.not.exhaustive@16:16
class T {
    int a(int i) {
        return switch (i) {
//             ^^^^^^ J22001 integral-selector-without-default
            case 0 -> -1;
        };
    }
    int b(String s) {
        return switch (s) {
//             ^^^^^^ J22001 string-selector-without-default
            case "a" -> 1;
        };
    }
    int c(Object o) {
        return switch (o) {
//             ^^^^^^ J22001 object-selector-without-unconditional-pattern
            case String t -> 1;
        };
    }
}
