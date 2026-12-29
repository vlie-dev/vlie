//! release: 16
//! verdict: javac 25.0.5 reject h=2aa3d64491b51f35 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@3:1 compiler.err.sealed.class.must.have.subclasses@3:8 compiler.err.expected@3:21
sealed interface Api permits Api, Unrelated {}
//~^ J27003 entries-of-an-unread-permits-clause
class Unrelated {}
