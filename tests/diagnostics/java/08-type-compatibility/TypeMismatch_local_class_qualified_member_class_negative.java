//! tests: J08001 local-class-qualified-member-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=68628e6e864a9445
import java.util.List;

class Out<T> {
    class In {
        T t;
    }
}

class Wrap<T> {
    class Mid {
        class In {
            T t;
        }
    }
}

class Uses {
    void local() {
        class Loc extends Out<String> {}
        Loc l = new Loc();
        Loc.In i = l.new In();
        String a = i.t;
        String b = l.new In().t;
    }

    void generic() {
        class Loc<A> extends Out<List<A>> {}
        Loc<String>.In i = new Loc<String>().new In();
        List<String> a = i.t;
    }

    void inherited() {
        class Mid extends Out<Integer> {}
        class Low extends Mid {}
        Low.In i = new Low().new In();
        Integer a = i.t;
    }

    void innerDeclaringClass() {
        class Base extends Wrap<String> {}
        class Down extends Base.Mid {
            Down() {
                new Base().super();
            }
        }
        Down.In i = new Down().new In();
        String a = i.t;
    }
}
