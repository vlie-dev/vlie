//! tests: J01098 import-with-single-semicolon
//! expect: none
//! release: 17
//! verdict: javac 27.0.1.1 accept h=036fd2d13dfe48eb
import java.util.List;
import java.util.Map;
class Near { List<Map<String, String>> a; }
