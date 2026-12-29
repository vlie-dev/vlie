//! tests: J01001 terminated-import-before-declaration
//! expect: none
//! verdict: javac 25.0.5 accept h=69e210faac0e1c4c
import java.util.List;
import java.util.Map;
@Deprecated
final class A { List<String> l; Map<String, String> m; }
record R(List<String> l) {}
