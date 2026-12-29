//! tests: J22018 default-after-both-values
//! preview: true
//! verdict: javac 27.0.1.1 reject h=0d97336584520861 compiler.err.default.and.both.boolean.values@9:13 compiler.err.default.and.both.boolean.values@20:13
class Flags {
    int pick(boolean flag) {
        return switch (flag) {
            case true -> 1;
            case false -> 2;
            default -> 3;
//~^ J22018 default-after-both-values
        };
    }

    int boxed(Boolean flag) {
        switch (flag) {
            case true:
                return 1;
            case false:
                return 2;
            default:
//~^ J22018 default-after-both-values
                return 3;
        }
    }
}
