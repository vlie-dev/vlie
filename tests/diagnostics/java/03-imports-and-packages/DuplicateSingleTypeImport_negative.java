//! tests: J03003 same-type-imported-twice
//! expect: none
//! verdict: javac 25.0.5 accept h=73c50bea3def40d5
import java.util.List;
import java.util.List;
class C { List<String> l; }
