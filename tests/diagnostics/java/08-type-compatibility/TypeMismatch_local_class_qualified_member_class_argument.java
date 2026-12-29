//! verdict: javac 27.0.1.1 reject h=0ff35ebbbfc9333d compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:27
import java.util.List;

class Out<T> {
    class In {
        T t;
        List<T> f;
    }
}

class Uses {
    void local() {
        class Loc extends Out<String> {}
        Loc.In i = new Loc().new In();
        var a = i.t;
        Integer n = a;
//                  ^ J08001 local-class-qualified-member-class-argument
        var b = i.f;
        List<Integer> m = b;
//                        ^ J08001 local-class-qualified-member-class-argument
    }

    void generic() {
        class Loc<A> extends Out<List<A>> {}
        Loc<String>.In i = new Loc<String>().new In();
        var a = i.t;
        List<Integer> n = a;
//                        ^ J08001 local-class-qualified-member-class-argument
    }
}
