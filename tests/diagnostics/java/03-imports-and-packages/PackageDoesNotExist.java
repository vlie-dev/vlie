//! verdict: javac 27.0.1.1 reject h=d029ee395526f053 compiler.err.doesnt.exist@2:11
import com.nowhere.*;
//~^ J03002 missing-package
class C {}
