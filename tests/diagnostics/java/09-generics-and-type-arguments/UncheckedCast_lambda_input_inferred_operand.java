//! tests: J09012 lambda-input-inferred-operand
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=6e7f8bf6e58b20c4 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@20:58 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@25:51
import java.util.List;

interface Filter<E> {
    boolean matches(E e);
}

interface Element {
    <E extends Element> List<E> getElements(Filter<E> filter);
}

class Finder {
    // Condition: `E` appears only in the inputs of an implicitly typed
    // lambda or a method reference, which bound nothing, so it resolves to
    // its bound `Element`, and the cast to `T` is unchecked (spoon's
    // `NullParentTest.get`).
    <T extends Element> T byClass(Class<T> type, Element root) {
        return (T) root.getElements(type::isInstance).get(0);
        //~^ J09012 lambda-input-inferred-operand
    }

    <T extends Element> T first(Element root) {
        return (T) root.getElements(x -> true).get(0);
        //~^ J09012 lambda-input-inferred-operand
    }

    // Near miss: the cast is to `Element`, which the result already is.
    Element any(Element root) {
        return root.getElements(x -> true).get(0);
    }
}
