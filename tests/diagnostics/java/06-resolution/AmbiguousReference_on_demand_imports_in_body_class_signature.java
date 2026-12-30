//! tests: J06003 on-demand-imports-in-body-class-signature
//! verdict: javac 27.0.1.1 reject h=2fd5a9f45a0d70a1 compiler.err.ref.ambiguous@11:23
// Two on-demand imports that make two types visible as `List` leave the name
// ambiguous in a local class's signature, as in a named class's (JLS 7.5.2).
import java.awt.*;
import java.util.*;

class Holder {
    void method() {
        class Local {
            void take(List list) {}
//                    ^^^^ J06003 on-demand-imports-in-body-class-signature
        }
    }
}
