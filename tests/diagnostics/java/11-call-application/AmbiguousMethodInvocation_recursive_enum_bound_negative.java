//! tests: J11006 recursive-enum-bound
//! compilation: J33005 J33006 J33007
//! release: 8
//! verdict: javac 27.0.1.1 accept h=af57fc0cfc35e634 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
import java.util.Collection;
import java.util.EnumSet;
import java.util.Set;

class EnumCopies {
    enum Choice { FIRST, SECOND }

    private final EnumSet<Choice> choices = EnumSet.allOf(Choice.class);

    EnumSet<Choice> copyField() {
        return EnumSet.copyOf(this.choices);
    }

    Set<Choice> copyParameter(EnumSet<Choice> values) {
        return EnumSet.copyOf(values);
    }

    EnumSet<Choice> copyCollection(Collection<Choice> values) {
        return EnumSet.copyOf(values);
    }

    static <E extends Enum<E>> String choose(EnumSet<E> values) {
        return "enum set";
    }

    static <E extends Enum<E>> Object choose(Collection<E> values) {
        return "collection";
    }

    String sourceOverload(EnumSet<Choice> values) {
        return choose(values);
    }
}
