//! release: 10
//! options: --add-modules java.xml.bind
//! tests: J04009 platform-module-added-at-release
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5492a5c3f10c4623
import javax.xml.bind.JAXBContext;

class PackageNotReadFromUnnamed_release_10_added_negative {
    JAXBContext context;
}
