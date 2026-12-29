//! source: 27
//! verdict: javac 27.0.1.1 reject h=9ff64a7d898a7b44 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@3:21
import jdk.incubator.vector.IntVector;
//~^ J04009 incubator-module-not-read

class PackageNotReadFromUnnamed_incubator {
    IntVector v;
}
