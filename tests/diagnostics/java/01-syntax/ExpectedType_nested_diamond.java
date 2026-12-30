//! verdict: javac 27.0.1.1 reject h=0e9ef405f3d9722e compiler.err.illegal.start.of.type@12:38 compiler.err.illegal.start.of.type@13:43 compiler.err.illegal.start.of.type@14:50 compiler.err.illegal.start.of.type@15:54 compiler.err.illegal.start.of.type@16:32
// Only the created type may leave out its type arguments, not one of them, and
// no member type follows its `<>`.
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

class Outer<T> {
    class Inner<U> {}

    Object list = new ArrayList<List<>>(); //~ J01007 nested-diamond
    Object map = new HashMap<String, List<>>(); //~ J01007 nested-diamond
    Object deep = new ArrayList<Map<String, List<>>>(); //~ J01007 nested-diamond
    Object bound = new ArrayList<List<? extends List<>>>(); //~ J01007 nested-diamond
    Object member = new Outer<>.Inner<String>(); //~ J01007 nested-diamond
    List<String> last = new ArrayList<>();
}
