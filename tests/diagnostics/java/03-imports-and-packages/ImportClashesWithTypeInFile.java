//! verdict: javac 27.0.1.1 reject h=5eabd34a1d7cfe46 compiler.err.already.defined.this.unit@2:1
import java.util.List;
//~^ J03007 import-of-a-type-the-file-declares

class List {}
