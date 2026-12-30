//! tests: J09017 member-of-raw-outer
//! tests: J09016 member-of-raw-outer
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=931eb7ea4d6b473c compiler.warn.unchecked.call.mbr.of.raw.type@34:18 compiler.warn.unchecked.call.mbr.of.raw.type@36:19 compiler.warn.unchecked.call.mbr.of.raw.type@44:18 compiler.warn.unchecked.call.mbr.of.raw.type@46:19 compiler.warn.unchecked.call.mbr.of.raw.type@55:14 compiler.warn.unchecked.call.mbr.of.raw.type@57:15 compiler.warn.unchecked.call.mbr.of.raw.type@59:23 compiler.warn.unchecked.call.mbr.of.raw.type@67:16 compiler.warn.unchecked.call.mbr.of.raw.type@69:17 compiler.warn.unchecked.call.mbr.of.raw.type@71:16 compiler.warn.unchecked.call.mbr.of.raw.type@72:27 compiler.warn.unchecked.call.mbr.of.raw.type@74:18 compiler.warn.unchecked.call.mbr.of.raw.type@76:17
import java.util.List;

class Out<T> {
    class Inn {
        void put(List<T> l) {}

        @SuppressWarnings("unchecked")
        void each(List<String>... ls) {}

        @SuppressWarnings("unchecked")
        void all(T... ts) {}
    }

    class Mid {
        class Deep {
            @SuppressWarnings("unchecked")
            void each(List<String>... ls) {}
        }
    }

    class Gen<X> {
        @SuppressWarnings("unchecked")
        void each(List<String>... ls) {}
    }

    @SuppressWarnings("rawtypes")
    static class Nested extends Out {
        void run(List raw, List<String> a) {
            Inn i = new Inn();
            i.put(raw);
            //~^ J09013 member-through-raw-supertype
            i.each(a, a);
            //~^ J09013 member-through-raw-supertype
        }
    }

    @SuppressWarnings("rawtypes")
    class InnerSub extends Out {
        void run(Inn i, List raw, List<String> a) {
            i.put(raw);
            //~^ J09013 member-through-raw-supertype
            i.each(a, a);
            //~^ J09013 member-through-raw-supertype
        }
    }
}

@SuppressWarnings("rawtypes")
class TopSub extends Out {
    void run(Inn i, List raw, List<String> a) {
        i.put(raw);
        //~^ J09013 member-through-raw-supertype
        i.each(a, a);
        //~^ J09013 member-through-raw-supertype
        new Inn().each(a, a);
        //~^ J09013 member-through-raw-supertype
    }
}

@SuppressWarnings("rawtypes")
class Calls {
    void run(Out.Inn inn, Out out, Out.Mid.Deep deep, Out.Gen gen, List raw, List<String> a) {
        inn.put(raw);
        //~^ J09013 member-through-raw-supertype
        inn.each(a, a);
        //~^ J09013 member-through-raw-supertype
        inn.all("x", "y");
        out.new Inn().each(a, a);
        //~^ J09013 member-through-raw-supertype
        deep.each(a, a);
        //~^ J09013 member-through-raw-supertype
        gen.each(a, a);
//              ^ J09013 source-class-through-raw-receiver
    }
}
