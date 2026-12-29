//! verdict: javac 27.0.1.1 reject h=33cd96107f243501 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:20 compiler.err.array.dimension.missing@3:29
class Arrays {
    int[] values = new int[];
//~^ J01079 neither-size-nor-initializer
//~^^ J08001 array-creation-without-a-size
}
