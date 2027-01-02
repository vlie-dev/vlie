//! preview: true
//! xlint: preview
//! tests: J27022 compatible-generic-constant
//! verdict: javac 27.0.1.1 reject h=ebf88243347a598e compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:18 compiler.err.constant.label.not.compatible@15:18 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@15:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:18
class GenericCasePreview {
    int mismatch(Comparable<String> v) {
        return switch(v) {
            case 1L -> 1;
            //~^ J08001
            default -> 0;
        };
    }
    int matches(Comparable<Long> v) {
        return switch(v) {
            case 1L -> 1;
            //~^ J27022 compatible-generic-constant
            //~^^ J22013
            default -> 0;
        };
    }
    int captured(Comparable<?> v) {
        return switch(v) {
            case 1L -> 1;
            //~^ J08001
            default -> 0;
        };
    }
}
