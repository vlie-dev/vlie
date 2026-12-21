//! preview: true
//! xlint: preview
//! verdict: javac 25.0.5 accept h=d954f470f84bd795 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@6:16
class Flags {
    boolean test(int n) {
        return n instanceof Integer i;
//~^ J27022 primitive-instanceof-operand
    }
}
