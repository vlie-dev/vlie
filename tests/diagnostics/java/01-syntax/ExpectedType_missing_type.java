//! verdict: javac 27.0.1.1 reject h=399fa97ec6b0f7ea compiler.err.illegal.start.of.type@7:10 compiler.err.illegal.start.of.type@8:17 compiler.err.illegal.start.of.type@9:9 compiler.err.illegal.start.of.type@12:34 compiler.err.expected@13:23 compiler.err.expected2@13:24 compiler.err.illegal.start.of.type@14:30 compiler.err.illegal.start.of.type@17:16 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@21:18 compiler.err.expected@21:19
// Each position that requires a type reports the one it lacks once.
import java.util.List;
import java.util.Map;

class Types {
    List<> empty; //~ J01007 missing-type
    Map<String, > trailing; //~ J01007 missing-type
    Map<, String> leading; //~ J01007 missing-type

    void casts(Object x) {
        boolean a = x instanceof ; //~ J01007 missing-type
        Object b = new ; //~ J01006
        Object c = (String & ) x; //~ J01007 missing-type
    }

    <T extends > void bound() {} //~ J01007 missing-type

    void caught() {
        try {
        } catch (e) { //~ J06007
        //~^ J01006
        }
    }
}
