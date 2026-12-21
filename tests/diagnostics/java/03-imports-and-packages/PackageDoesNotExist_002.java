//! verdict: javac 25.0.5 reject h=1b74dba843d6520f compiler.err.doesnt.exist@2:23
import totally.made.up.pkg.*;
//~^ J03002 missing-package
class C {}
