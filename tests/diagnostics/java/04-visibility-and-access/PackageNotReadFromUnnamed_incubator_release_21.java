//! release: 21
//! tests: J04009 incubator-module-not-read-at-release
//! verdict: javac 27.0.1.1 reject h=2a5a4ff9e46c19de compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@4:21
import jdk.incubator.vector.IntVector;
//~^ J04009 incubator-module-not-read-at-release

class PackageNotReadFromUnnamed_incubator_release_21 {
    IntVector vector;
}
