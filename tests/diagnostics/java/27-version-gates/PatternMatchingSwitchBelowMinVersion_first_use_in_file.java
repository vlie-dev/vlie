//! release: 17
//! tests: J27006 first-use-in-file
//! verdict: javac 27.0.1.1 reject h=9407478aa990e5e4 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@7:18
class Selectors {
    int pattern(Object value) {
        return switch (value) {
            case String text -> text.length();
//               ^^^^^^^^^^^ J27006 first-use-in-file
            default -> 0;
        };
    }

    int plain(Object value) {
        switch (value) {
            default:
                return 1;
        }
    }
}
