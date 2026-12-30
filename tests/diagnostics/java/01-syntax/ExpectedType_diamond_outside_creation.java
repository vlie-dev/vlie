//! verdict: javac 27.0.1.1 reject h=360022b7b506a814 compiler.err.illegal.start.of.type@7:10 compiler.err.illegal.start.of.type@9:10 compiler.err.illegal.start.of.type@14:14 compiler.err.illegal.start.of.type@15:29
// `<>` infers type arguments for a creation and stands nowhere else.
import java.util.ArrayList;
import java.util.List;

class Diamonds {
    List<> field = new ArrayList<>(); //~ J01007 diamond-outside-creation

    List<> result() { //~ J01007 diamond-outside-creation
        return null;
    }

    void locals(Object x) {
        List<> local = null; //~ J01007 diamond-outside-creation
        Object cast = (List<>) x; //~ J01007 diamond-outside-creation
    }
}
