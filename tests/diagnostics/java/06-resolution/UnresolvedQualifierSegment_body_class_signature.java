//! tests: J06001 body-class-signature-names-type-of-missing-package
//! verdict: javac 27.0.1.1 reject h=047e17d51570c1d0 compiler.err.doesnt.exist@9:21 compiler.err.doesnt.exist@13:17
// A qualified type in a local or anonymous class's signature whose qualifier
// names neither a type in scope nor a package that exists is read as a
// missing package (JLS 6.5.5.2).
class Holder {
    void method() {
        class Local {
            nope.pkg.Widget field;
//          ^^^^^^^^ J06001 body-class-signature-names-type-of-missing-package
        }
        Object anonymous = new Object() {
            gone.Part make() {
//          ^^^^ J06001 body-class-signature-names-type-of-missing-package
                return null;
            }
        };
    }
}
