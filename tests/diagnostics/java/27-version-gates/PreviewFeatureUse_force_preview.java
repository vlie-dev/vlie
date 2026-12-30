//! tests: J27022 force-preview
//! preview: true
//! xlint: preview
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 accept h=2031f90652903dd5 compiler.warn.preview.feature.use.plural(compiler.misc.feature.var.syntax.in.implicit.lambda,-)@9:43 compiler.warn.preview.feature.use.plural(compiler.misc.feature.var.syntax.in.implicit.lambda,-)@11:43 compiler.warn.preview.feature.use.plural(compiler.misc.feature.records,-)@13:9
import java.util.function.Function;
class PreviewFeatureUse {
    void test() {
        Function<String, String> f = (var s) -> s;
//~^ J27022 force-preview
        Function<String, String> g = (var s) -> s;
//~^ J27022 force-preview
        record R() {}
//~^ J27022 force-preview
    }
}
