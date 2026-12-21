//! tests: J06003 type-as-qualifier
//! verdict: javac 25.0.5 reject h=b80b9b189a80401d compiler.err.ref.ambiguous@8:16
import java.util.*;
import java.awt.*;

class Uses {
    Object call() {
        return List.of();
//             ^^^^ J06003 type-as-qualifier
    }

    Object known() {
        return Map.of();
    }
}
