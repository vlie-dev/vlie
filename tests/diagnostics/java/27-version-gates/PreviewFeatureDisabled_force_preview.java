//! tests: J27011 force-preview
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 reject h=61f63f69422cc5a4 compiler.err.preview.feature.disabled(compiler.misc.feature.case.null,-)@8:18 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.var.syntax.in.implicit.lambda,-)@12:43
import java.util.function.Function;
class PreviewFeatureDisabled {
    void m(String s) {
        switch (s) {
            case null:
//~^ J27011 force-preview
            default:
        }
        Function<String, String> f = (var t) -> t;
//~^ J27011 force-preview
        Function<String, String> g = (var t) -> t;
    }
}
