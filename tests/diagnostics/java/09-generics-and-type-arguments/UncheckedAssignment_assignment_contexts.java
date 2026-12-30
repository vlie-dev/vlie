//! tests: J09011 assignment-context
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=face0c9665a480b7 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@13:26 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@15:34 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@19:27 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@25:16 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@29:41 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@32:16
import java.util.ArrayList;
import java.util.List;
import java.util.function.Supplier;

@SuppressWarnings("rawtypes")
class Holder {
    static List RAW = new ArrayList();

    // Condition: a field's initializer, an instance and a static one.
    List<String> field = RAW;
//                       ^^^ J09011 assignment-context
    static List<String> shared = new ArrayList();
//                               ^^^ J09011 assignment-context

    // Condition: an array initializer's element.
    List<String>[] rows = new List[] {RAW};
//                        ^^^ J09011 assignment-context

    // Condition: a `return` value and a lambda's result, an expression body
    // and a block's `return`.
    List<String> get() {
        return RAW;
//             ^^^ J09011 assignment-context
    }

    Supplier<List<String>> made = () -> RAW;
//                                      ^^^ J09011 assignment-context
    Supplier<List<String>> block = () -> {
        return RAW;
//             ^^^ J09011 assignment-context
    };
}
