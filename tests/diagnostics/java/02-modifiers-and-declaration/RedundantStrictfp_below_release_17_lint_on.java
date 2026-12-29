//! tests: J02017 below-release-17-lint-on
//! release: 11
//! xlint: strictfp
//! verdict: javac 27.0.1.1 accept h=ad8655514264ec47 compiler.warn.strictfp@5:10 compiler.warn.strictfp@7:21 compiler.warn.strictfp@12:14
strictfp class Calc {
//~^ J02017 below-release-17-lint-on
    strictfp double half(double x) {
        //~^ J02017 below-release-17-lint-on
        return x / 2;
    }

    strictfp interface Op {
        //~^ J02017 below-release-17-lint-on
    }
}
