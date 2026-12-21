//! tests: J30003 package-not-proprietary-without-modules
//! source: 8
//! compilation: J33005 J33006 J33007 J33008
//! verdict: javac 25.0.5 accept h=bea7fd360a78da78 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.source.no.bootclasspath(compiler.misc.source.no.bootclasspath.with.target,-)@0:0
// `ct.properties` marks `com.sun.net.httpserver` with a profile alone.
class Server {
    com.sun.net.httpserver.HttpServer server;
}
