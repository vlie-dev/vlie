//! tests: J03003 same-type-imported-twice
//! expect: none
//! verdict: javac 27.0.1.1 accept h=73c50bea3def40d5
import java.util.List;
import java.util.List;
class C { List<String> l; }
