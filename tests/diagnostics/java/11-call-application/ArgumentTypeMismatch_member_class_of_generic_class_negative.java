//! tests: J11003 member-class-of-generic-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1f7e7224977ffff1
// An inner class of a generic class, named by its simple name in a
// parameter and in a body, is the same type `Builder<T, A>.Alias` in both
// (JLS 8.1.3, 4.8), so a list of it passes to the method that declares it
// (micronaut's `AbstractAnnotationMetadataBuilder.processAliases`).
import java.util.ArrayList;
import java.util.List;

abstract class Builder<T, A> {
    private void process(Object value, List<Alias> aliases) {
        aliases.add(new Alias(new Processed(), 1));
        List<Alias> cascaded = new ArrayList<>(2);
        process(value, cascaded);
        process(value, aliases);
    }

    void entry() {
        List<Alias> introduced = new ArrayList<>(3);
        process(null, introduced);
        Processed processed = aliases(new Processed(), introduced);
    }

    private Processed aliases(Processed processed, List<Alias> aliases) {
        return processed;
    }

    private final class Processed { }

    private final class Alias {
        private final Processed annotation;
        private final int index;

        private Alias(Processed annotation, int index) {
            this.annotation = annotation;
            this.index = index;
        }
    }
}
