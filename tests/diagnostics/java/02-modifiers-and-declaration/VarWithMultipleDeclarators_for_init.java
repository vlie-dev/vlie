//! tests: J02001 for-init-declarators
//! verdict: javac 25.0.5 reject h=e77512089feed16e compiler.err.restricted.type.not.allowed.compound@5:14
class C {
    void m() {
        for (var i = 0, j = 10; i < j; i++) {
            //~^ J02001 for-init-declarators
        }
    }
}
