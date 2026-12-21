//! verdict: javac 25.0.5 reject h=c4a95d9d10c59058 compiler.err.doesnt.exist@2:24
import org.doesnotexist.library.*;
//~^ J03002 missing-package
class C {}
