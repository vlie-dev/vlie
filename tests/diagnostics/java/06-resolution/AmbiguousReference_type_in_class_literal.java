//! tests: J06003 type-in-class-literal
//! tests: J06007 unknown-type-in-class-literal
//! verdict: javac 27.0.1.1 reject h=46f33310548c0918 compiler.err.ref.ambiguous@9:16 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@14:16
import java.util.*;
import java.awt.*;

class Uses {
    int ambiguous() {
        return List.class.hashCode();
//             ^^^^^^^^^^ J06003 type-in-class-literal
    }

    int missing() {
        return Missing.class.hashCode();
//             ^^^^^^^^^^^^^ J06007 unknown-type-in-class-literal
    }

    int known() {
        return Map.class.hashCode() + int.class.hashCode() + void.class.hashCode() + String[].class.hashCode();
    }
}
