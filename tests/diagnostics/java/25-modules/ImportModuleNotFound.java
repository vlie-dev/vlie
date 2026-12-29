//! verdict: javac 27.0.1.1 reject h=c228d4cd356985d9 compiler.err.import.module.not.found@2:1
import module no.such.mod;
//~^ J25011 unknown-module-from-unnamed-module
class C {}
