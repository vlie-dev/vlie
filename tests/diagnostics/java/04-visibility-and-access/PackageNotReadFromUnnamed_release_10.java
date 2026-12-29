//! release: 10
//! tests: J04009 platform-module-not-read-at-release
//! verdict: javac 27.0.1.1 reject h=927161ed5b678ad9 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read.from.unnamed,-)@4:17
import javax.xml.bind.JAXBContext;
//~^ J04009 platform-module-not-read-at-release

class PackageNotReadFromUnnamed_release_10 {
    JAXBContext context;
}
