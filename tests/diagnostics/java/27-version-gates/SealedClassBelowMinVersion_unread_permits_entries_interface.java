//! release: 16
//! verdict: javac 27.0.1.1 reject h=2775ec5e0cf90d45 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@3:1 compiler.err.sealed.class.must.have.subclasses@3:8 compiler.err.expected@3:21
sealed interface Api permits Api, Unrelated {}
//~^ J27003 entries-of-an-unread-permits-clause
//~^^ J14017 permits-clause-below-release-17
//                   ^ J01021
class Unrelated {}
