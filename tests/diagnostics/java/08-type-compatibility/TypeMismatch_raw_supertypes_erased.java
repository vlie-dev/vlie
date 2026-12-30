//! verdict: javac 27.0.1.1 reject h=a325f2fa6b72991f compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@41:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@42:31 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@43:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@44:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@45:31 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@46:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@47:25
import java.util.ArrayList;
import java.util.List;

// Every supertype of a raw type is erased (JLS 4.8), one it reaches through a
// class without type parameters included, so a member it inherits has an erased
// type, and the raw supertype converts to any parameterization.
@SuppressWarnings({"rawtypes", "unchecked"})
class Erased<O> {
    static class Scale<T> {
        T unit;

        T get() {
            return null;
        }
    }

    static class Wide<X> extends Scale<String> {}

    static class Fixed extends Scale<String> {}

    static class Between<X> extends Fixed {}

    static class Child extends Between {}

    static class Strings<X> extends ArrayList<String> {}

    static <T> T element(Scale<T> scale) {
        return null;
    }

    void conversions(Wide wide, Between between, Child child, Strings strings) {
        Scale<O> a = wide;
        Scale<O> b = between;
        Scale<O> c = child;
        List<Integer> d = strings;
        Object e = element(child);
    }

    void members(Wide wide, Between between, Child child, Strings strings) {
        String a = wide.get(); //~ J08001 raw-supertypes-erased
        String b = between.get(); //~ J08001 raw-supertypes-erased
        String c = child.get(); //~ J08001 raw-supertypes-erased
        String d = child.unit; //~ J08001 raw-supertypes-erased
        String e = strings.get(0); //~ J08001 raw-supertypes-erased
        String f = element(wide); //~ J08001 raw-supertypes-erased
        for (String s : strings) { //~ J08001 raw-supertypes-erased
        }
    }
}
