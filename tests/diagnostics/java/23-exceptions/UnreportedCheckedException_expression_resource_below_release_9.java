//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=9fb6ba3da80b78e1 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.unreported.exception.need.to.catch.or.throw@7:14 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.var.in.try.with.resources,-)@7:16
class ExpressionResourceBelowNine {
    void m() {
        AutoCloseable ac = new CloseableImpl();
        try (ac) {
//           ^ J27014 variable-as-try-resource-below-release-9
//           ^ J23001 expression-resource-close-throws
        }
    }
}

class CloseableImpl implements AutoCloseable {
    @Override
    public void close() throws Exception {
    }
}
