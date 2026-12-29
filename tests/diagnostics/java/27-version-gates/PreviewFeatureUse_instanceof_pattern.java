//! preview: true
//! xlint: preview
//! verdict: javac 27.0.1.1 accept h=8cc721309a60fb58 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@6:29
class Flags {
    boolean test(Object o) {
        return o instanceof int i;
//~^ J27022 primitive-instanceof-pattern
    }
}
