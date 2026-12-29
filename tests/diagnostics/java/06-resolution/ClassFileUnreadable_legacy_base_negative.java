//! tests: J06009 readable-base-class
//! from: httpcomponents-client/UnixDomainProxyServer.java
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=fa8399e45c9798d1 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
// The Java 7 base class of a socket library is visible to the Java 8 test compilation.
// ===== file: classfiles/com/example/Gate.class =====
cafebabe000000330005070002010010636f6d2f6578616d706c652f47617465
0700040100106a6176612f6c616e672f4f626a65637400210001000300000000
00000000
// ===== file: Proxy.java =====
import com.example.Gate;
class Proxy { Gate socket; }
