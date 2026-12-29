//! tests: J09017 member-of-raw-supertype
//! tests: J09016 member-of-raw-supertype
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=a72388d2d1921500 compiler.warn.unchecked.call.mbr.of.raw.type@30:14 compiler.warn.unchecked.call.mbr.of.raw.type@35:12 compiler.warn.unchecked.call.mbr.of.raw.type@36:17 compiler.warn.unchecked.call.mbr.of.raw.type@38:18 compiler.warn.unchecked.call.mbr.of.raw.type@40:13 compiler.warn.unchecked.call.mbr.of.raw.type@41:12 compiler.warn.unchecked.call.mbr.of.raw.type@42:17 compiler.warn.unchecked.call.mbr.of.raw.type@50:15 compiler.warn.unchecked.call.mbr.of.raw.type@57:15 compiler.warn.unchecked.call.mbr.of.raw.type@67:16 compiler.warn.unchecked.call.mbr.of.raw.type@69:17 compiler.warn.unchecked.call.mbr.of.raw.type@71:16 compiler.warn.unchecked.call.mbr.of.raw.type@73:16 compiler.warn.unchecked.call.mbr.of.raw.type@75:30 compiler.warn.unchecked.call.mbr.of.raw.type@77:18 compiler.warn.unchecked.call.mbr.of.raw.type@79:32 compiler.warn.unchecked.call.mbr.of.raw.type@81:20 compiler.warn.unchecked.call.mbr.of.raw.type@83:20 compiler.warn.unchecked.call.mbr.of.raw.type@85:9 compiler.warn.unchecked.call.mbr.of.raw.type@89:24
import java.util.ArrayList;
import java.util.List;

class Box<E> {
    Box() {}

    Box(List<E> l) {}

    void put(List<E> l) {}

    @SuppressWarnings("unchecked")
    void take(E... es) {}

    @SuppressWarnings("unchecked")
    <U> void gen(U... us) {}

    @SuppressWarnings("unchecked")
    <U> U one(U first, U... rest) {
        return first;
    }
}

@SuppressWarnings("rawtypes")
class RawBox extends Box {
    RawBox(List raw) {
        super(raw);
        //~^ J09013 member-through-raw-supertype
    }

    void run(List raw, List<String> a) {
        put(raw);
        this.put(raw);
        //~^ J09013 member-through-raw-supertype
        super.put(raw);
//               ^ J09013 source-class-through-raw-receiver
        take(a, a);
        gen(a, a);
        this.one(a, a);
        //~^ J09013 member-through-raw-supertype
    }
}

@SuppressWarnings({"rawtypes", "serial"})
class RawList extends ArrayList {
    void run(List raw) {
        addAll(raw);
    }
}

@SuppressWarnings("rawtypes")
class RawListChild extends RawList {
    void run(List raw, List<String> a) {
        addAll(0, raw);
        put(a);
    }

    void put(List<String> l) {}
}

class Calls {
    @SuppressWarnings("rawtypes")
    void run(RawBox box, Box plain, RawListChild list, List raw, List<String> a) {
        box.put(raw);
        //~^ J09013 member-through-raw-supertype
        box.take(a);
        //~^ J09013 member-through-raw-supertype
        box.gen(a, a);
        //~^ J09013 member-through-raw-supertype
        box.one(a, a);
        //~^ J09013 member-through-raw-supertype
        box.<List<String>>gen(a, a);
        //~^ J09013 member-through-raw-supertype
        plain.gen(a, a);
//               ^ J09013 source-class-through-raw-receiver
        plain.<List<String>>one(a, a);
//                             ^ J09013 source-class-through-raw-receiver
        list.addAll(raw);
        //~^ J09013 member-through-raw-supertype
        list.addAll(0, raw);
        //~^ J09013 member-through-raw-supertype
        new Box(raw);
        //~^ J09013 member-through-raw-supertype
        new Object() {
            void inner(List r) {
                box.put(r);
                //~^ J09013 member-through-raw-supertype
            }
        };
    }
}
