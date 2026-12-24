//! source: 25
//! verdict: javac 25.0.5 reject h=78e500ea0c0c8593 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@3:21
import jdk.incubator.vector.IntVector;
//~^ J04009 incubator-module-not-read

class PackageNotReadFromUnnamed_incubator {
    IntVector v;
}
