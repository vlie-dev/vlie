//! tests: J22019 pattern-after-both-values
//! preview: true
//! verdict: javac 27.0.1.1 reject h=25cf0128e97eec0d compiler.err.unconditional.pattern.and.both.boolean.values@9:18
class Flags {
    int pick(boolean flag) {
        return switch (flag) {
            case true -> 1;
            case false -> 2;
            case boolean b -> 3;
//~^ J22019 pattern-after-both-values
        };
    }
}
