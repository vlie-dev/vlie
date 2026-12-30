//! tests: J03006 single-static-import-from-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3b23cbe04fa45f13
import static java.lang.Math.max;
class C { int m() { return max(1, 2); } }
