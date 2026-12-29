//! verdict: javac 27.0.1.1 reject h=db9793a0c5a95e2f compiler.err.expected@2:22 compiler.err.expected@4:21
import java.util.List
//                   ^ J01001 import-before-declaration
import java.util.Map
//                  ^ J01001 import-before-declaration
@Deprecated
final class A { List<String> l; Map<String, String> m; }
