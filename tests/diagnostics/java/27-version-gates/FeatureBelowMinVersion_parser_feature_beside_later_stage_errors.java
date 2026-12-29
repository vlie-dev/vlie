//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=e4fdccabb24fd565 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.private.intf.methods,-)@7:19 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:13
// javac's parser checks a private interface method, so the file is
// attributed no further.
interface T {
    private void f() {}
//  ^^^^^^^^^^^^^^ J27014 parser-feature-beside-later-stage-errors
    int x = "s";
//~^ J08001
}
