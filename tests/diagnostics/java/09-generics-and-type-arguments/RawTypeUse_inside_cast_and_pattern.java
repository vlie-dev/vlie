//! tests: J09010 argument-of-cast-or-pattern-type
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=150a69b1f4d28ac9 compiler.warn.raw.class.use@9:26 compiler.warn.raw.class.use@11:39 compiler.warn.raw.class.use@16:26 compiler.warn.raw.class.use@19:18
import java.util.List;
import java.util.Map;

class Checks {
    // Condition: a type argument of a cast's type is a use of its own.
    Object first = (List<List>) null;
//                       ^^^^ J09010 argument-of-cast-or-pattern-type
    Object entry = (Map.Entry<String, List>) null;
//                                    ^^^^ J09010 argument-of-cast-or-pattern-type

    // Condition: a type pattern's type declares a variable of a raw type.
    void run(Object o) {
        if (o instanceof List l) {}
//                       ^^^^ J09010 argument-of-cast-or-pattern-type
        switch (o) {
            case List x -> {}
//               ^^^^ J09010 argument-of-cast-or-pattern-type
            default -> {}
        }
    }
}
