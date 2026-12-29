//! verdict: javac 27.0.1.1 reject h=5192de1fdd89ea64 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:11 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:18
// A field names a member type that neither a source class nor a class file
// has.
class Holder {}

class Use {
    Holder.Nope source;
    //~^ J06007 missing-field-type
    java.util.Map.Nope library;
    //~^ J06007 missing-field-type
}
