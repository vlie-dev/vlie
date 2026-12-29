//! tests: J06007 type-from-module-import
//! tests: J06007 on-demand-import-shadows-module-import
//! expect: none
//! verdict: javac 27.0.1.1 accept h=57c5b5212e6ad94f
import module java.base;
import java.awt.*;

class T {
    Object f(Object o) { return (Map<?, ?>) o; }
    Object g(Object o) { return (List) o; }
}
