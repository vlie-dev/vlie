//! tests: J13012 overrides-object-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7779bf658c420e1d
class T { @Override public String toString() { return ""; } }
