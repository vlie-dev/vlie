//! tests: J14040 local-non-subclass-in-permits
//! tests: J14024 indirectly-local-sealed-subtypes
//! tests: J14010 local-enum-superclass
//! verdict: javac 27.0.1.1 reject h=22791970556b41b0 compiler.err.invalid.permits.clause(compiler.misc.doesnt.extend.sealed,-)@10:56 compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@16:19 compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@18:13 compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@20:24 compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@25:15 compiler.err.enum.types.not.extensible@29:9 compiler.err.cant.inherit.from.final@29:45
class SealedLocalAndPermits {
    sealed interface Root permits GoodRoot {}
    final class GoodRoot implements Root {}

    class UnrelatedMember {}
    sealed class MemberSealed permits MemberPermitted, UnrelatedMember {}
    //~^ J14040 local-non-subclass-in-permits
    final class MemberPermitted extends MemberSealed {}

    void check() {
        class Wrapper {
            final class NestedInLocal implements Root {}
            //~^ J14024 indirectly-local-sealed-subtypes
            record RecordInLocal() implements Root {}
            //~^ J14024 indirectly-local-sealed-subtypes
            non-sealed interface InterfaceInLocal extends Root {}
            //~^ J14024 indirectly-local-sealed-subtypes
        }

        enum LocalKind { ONE {} }
        final class ExtendsLocalSealedEnum extends LocalKind {}
        //~^ J14024 indirectly-local-sealed-subtypes

        enum PlainLocalKind { ONE }
        class ExtendsLocalPlainEnum extends PlainLocalKind {}
        //~^ J13011
        //~^^ J14010 local-enum-superclass
    }
}
