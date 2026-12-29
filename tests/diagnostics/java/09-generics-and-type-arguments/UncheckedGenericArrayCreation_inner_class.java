//! tests: J09016 inner-class-member
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=cb2440da600ec232 compiler.warn.unchecked.generic.array.creation@12:17 compiler.warn.unchecked.generic.array.creation@14:22 compiler.warn.unchecked.generic.array.creation@20:19 compiler.warn.unchecked.generic.array.creation@23:19 compiler.warn.unchecked.generic.array.creation@25:23 compiler.warn.unchecked.generic.array.creation@32:19 compiler.warn.unchecked.generic.array.creation@34:23 compiler.warn.unchecked.generic.array.creation@41:17 compiler.warn.unchecked.generic.array.creation@43:27 compiler.warn.unchecked.generic.array.creation@45:27
import java.util.List;

class Out<T> {
    class Inn {
        @SuppressWarnings("unchecked")
        void each(List<String>... ls) {}

        void again(List<String> a) {
            each(a, a);
            //~^ J09016 inner-class-member
            this.each(a, a);
            //~^ J09016 inner-class-member
        }
    }

    void run(Inn given, List<String> a) {
        given.each(a, a);
        //~^ J09016 inner-class-member
        Inn local = new Inn();
        local.each(a, a);
        //~^ J09016 inner-class-member
        new Inn().each(a, a);
        //~^ J09016 inner-class-member
    }
}

class Sub extends Out<String> {
    void run(Inn given, List<String> a) {
        given.each(a, a);
        //~^ J09016 inner-class-member
        new Inn().each(a, a);
        //~^ J09016 inner-class-member
    }
}

class Calls {
    void run(Out<String>.Inn inn, Out<Integer> out, Sub sub, List<String> a) {
        inn.each(a, a);
        //~^ J09016 inner-class-member
        out.new Inn().each(a, a);
        //~^ J09016 inner-class-member
        sub.new Inn().each(a, a);
        //~^ J09016 inner-class-member
    }
}
