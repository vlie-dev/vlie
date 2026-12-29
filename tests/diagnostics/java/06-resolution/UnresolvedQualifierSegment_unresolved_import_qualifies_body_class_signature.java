//! release: 25
//! tests: J06001 unresolved-import-qualifies-body-class-signature
//! verdict: javac 25.0.5 reject h=0c3115d0a1367acf compiler.err.doesnt.exist@7:12 compiler.err.doesnt.exist@13:14
// A single-type import of a class that doesn't exist imports no type, so
// `X.Y` in a local class's signature reads `X` as a package, which doesn't
// exist either (JLS 6.5.5.2, 7.5.1).
import nope.X;
//~^ J03001

class Holder {
    void method() {
        class Local {
            X.Y field;
//          ^ J06001 unresolved-import-qualifies-body-class-signature
        }
    }
}
