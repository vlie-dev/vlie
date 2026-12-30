//! from: grpc/grpc-java@3a89f0c6 android-interop-testing/src/generated/debug/grpc
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7c1a7d2764375304
// ===== file: library/rpc/GreeterGrpc.java =====
// MODULE: :library ->
package rpc;
public class GreeterGrpc {}
// ===== file: app/SyncGrpcJava.java =====
// MODULE: :app -> :library
import rpc.GreeterGrpc;

class SyncGrpcJava {
    GreeterGrpc client;
}
