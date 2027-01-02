//! verdict: javac 27.0.1.1 reject h=7d9f6653c34358b2 compiler.err.ref.ambiguous@5:40
import java.util.*;
import java.awt.*;

class C { Object f(Object o) { return (List) o; } }
//                                     ^^^^ J06003 type-from-two-on-demand-imports
