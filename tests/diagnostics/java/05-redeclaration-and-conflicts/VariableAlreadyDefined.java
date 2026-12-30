//! verdict: javac 27.0.1.1 reject h=7c1136998186039d compiler.err.already.defined(-,kindname.variable)@7:13 compiler.err.already.defined(-,kindname.variable)@9:16 compiler.err.already.defined(-,kindname.variable)@11:40
import java.util.function.Function;

class Scopes {
    void locals(int n) {
        int count = 1;
        int count = 2;
//          ^ J05005 local-declared-twice-in-one-block
        String n = "";
//             ^ J05005 local-named-as-a-parameter
        Function<Integer, Integer> f = count -> count + 1;
//                                     ^ J05005 lambda-parameter-named-as-a-local
    }
}
