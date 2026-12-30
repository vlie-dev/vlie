//! tests: J09017 anonymous-diamond
//! xlint: unchecked
//! verdict: javac 27.0.1.1 reject h=17a9f5067e1155ee compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@32:20 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@32:36 compiler.warn.unchecked.call.mbr.of.raw.type@32:41 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@36:32 compiler.warn.unchecked.call.mbr.of.raw.type@38:17 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@44:29 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@44:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@44:45 compiler.warn.unchecked.call.mbr.of.raw.type@44:50 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@53:29 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@53:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@53:30 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@53:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@53:46 compiler.warn.unchecked.call.mbr.of.raw.type@53:51 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@65:29 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@65:29 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@65:30 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@65:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@65:46 compiler.warn.unchecked.meth.invocation.applied(-,kindname.constructor)@75:15 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@75:37 compiler.warn.unchecked.call.mbr.of.raw.type@75:42 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@80:27
import java.util.List;

class Creations {
    static class Cell<T> {
        Cell(T value, List<T> others) {}

        T get() {
            return null;
        }

        void set(T value) {}
    }

    static <T> T first(Cell<T> cell) {
        return null;
    }

    class Inner<T> {
        Inner(List<T> first, List<T> second) {}

        T get() {
            return null;
        }
    }

    // The anonymous class extends the raw class, whose members are erased.
    @SuppressWarnings("rawtypes")
    void members(List raw) {
        var cell = new Cell<>("s", raw) {};
        //~^ J09017 anonymous-diamond
        //~^^ J09011 invocation-argument
        //~^^^ J09013 constructor-of-raw-type
        String value = cell.get();
        //~^ J08001
        cell.set("t");
        //~^ J09013
    }

    @SuppressWarnings("rawtypes")
    void target(List raw) {
        Cell<String> cell = new Cell<>("s", raw) {};
        //~^ J09017 anonymous-diamond
        //~^^ J09011 invocation-argument
        //~^^^ J09013 constructor-of-raw-type
        //~^^^^ J09011
    }

    @SuppressWarnings("rawtypes")
    void argument(List raw) {
        String value = first(new Cell<>("s", raw) {});
        //~^ J09017 anonymous-diamond
        //~^^ J09011 invocation-argument
        //~^^^ J09013 constructor-of-raw-type
        //~^^^^ J09017 anonymous-diamond
        //~^^^^^ J09011 invocation-argument
        //~^^^^^^ J08001
    }

    // A plain diamond is erased as an argument in the same way.
    @SuppressWarnings("rawtypes")
    void plainArgument(List raw) {
        String value = first(new Cell<>("s", raw));
        //~^ J09017 anonymous-diamond
        //~^^ J09011 invocation-argument
        //~^^^ J09017 anonymous-diamond
        //~^^^^ J09011 invocation-argument
        //~^^^^^ J08001
    }

    @SuppressWarnings("rawtypes")
    void qualified(Creations outer, List<?> captured, List raw) {
        outer.new Inner<>(captured, raw) {
            //~^ J09017 anonymous-diamond
            //~^^ J09011 invocation-argument
            //~^^^ J09013 constructor-of-raw-type
            private String read() {
                return get();
                //~^ J08001
            }
        };
    }

    // Without an unchecked conversion the supertype keeps its argument.
    void checked(Creations outer, List<String> strings) {
        Inner<String> inner = outer.new Inner<>(strings, strings) {};
        var cell = new Cell<>("s", strings) {};
        String value = cell.get();
        cell.set("t");
    }
}
