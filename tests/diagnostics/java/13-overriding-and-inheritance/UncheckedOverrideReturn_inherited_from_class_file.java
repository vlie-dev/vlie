//! tests: J13018 class-file-implementation-reached-raw
//! xlint: unchecked
//! verdict: javac 27.0.1.1 reject h=83fc871360fb6c4a compiler.err.enum.no.subclassing@7:1 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.implement,-)@7:1
// `Enum.describeConstable()` returns `Optional<EnumDesc<E>>`; a raw `Enum`
// erases it to `Optional`, which implements `Constable.describeConstable()`'s
// `Optional<? extends ConstantDesc>` only by an unchecked conversion.
class RawEnum extends Enum {}
//~^ J13018 class-file-implementation-reached-raw
//~^^ J14021
