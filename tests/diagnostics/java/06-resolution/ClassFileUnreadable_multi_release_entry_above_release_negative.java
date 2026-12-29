//! tests: J06009 versioned-entry-above-the-release
//! from: httpcomponents-client/httpclient5-testing/src/test/java/org/apache/hc/client5/testing/extension/sync/UnixDomainProxyServer.java
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=3c878f26140f41bc compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
// A Java 8 compilation reads a multi-release socket library's base class,
// never its versioned entry above the release, whose class file javac
// can't read.
// ===== file: classpath/socket/META-INF/MANIFEST.MF =====
Manifest-Version: 1.0
Multi-Release: true

// ===== file: classpath/socket/com/example/Gate.class =====
cafebabe000000330005070002010010636f6d2f6578616d706c652f47617465
0700040100106a6176612f6c616e672f4f626a65637400210001000300000000
00000000
// ===== file: classpath/socket/META-INF/versions/26/com/example/Gate.class =====
cafebabe000000470005070002010010636f6d2f6578616d706c652f47617465
0700040100106a6176612f6c616e672f4f626a65637400210001000300000000
00000000
// ===== file: Proxy.java =====
import com.example.Gate;
class Proxy { Gate socket; }
