//! tests: J30003 package-proprietary-without-modules
//! tests: J30003 import-selects-proprietary-class
//! tests: J30003 static-qualifier
//! source: 8
//! compilation: J33005 J33006 J33007 J33008
//! verdict: javac 27.0.1.1 accept h=176213aef3394732 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.source.no.bootclasspath(compiler.misc.source.no.bootclasspath.with.target,-)@0:0 compiler.warn.sun.proprietary@10:24 compiler.warn.sun.proprietary@12:24 compiler.warn.sun.proprietary@17:9 compiler.warn.sun.proprietary@17:34 compiler.warn.sun.proprietary@20:19
// Below source 9 with no `--release`, javac reads the runtime image without
// the module system, and its `ct.properties` marks `sun.security.jca` and
// `sun.nio.ch` proprietary, though no module exports them.
import sun.security.jca.ProviderList;
//                     ^^^^^^^^^^^^^ J30003 import-selects-proprietary-class
import sun.security.jca.Providers;
//                     ^^^^^^^^^^ J30003 import-selects-proprietary-class

class Registry {
    void swap() {
        ProviderList providers = Providers.getProviderList();
//      ^^^^^^^^^^^^ J30003 package-proprietary-without-modules
//                               ^^^^^^^^^ J30003 static-qualifier
        sun.nio.ch.DirectBuffer buffer = null;
//                ^^^^^^^^^^^^^ J30003 package-proprietary-without-modules
    }
}
