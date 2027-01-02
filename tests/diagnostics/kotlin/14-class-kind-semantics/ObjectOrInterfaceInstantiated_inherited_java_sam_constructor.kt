//! tests: K14035 inherited-java-sam-source
//! tests: K14035 inherited-java-sam-binary
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=5a77dd4e34af3ad8
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Compiled with javac --release 8 -g:none from:
// package api;
// public interface First<T> { T get(); }
// public interface Second<T> { T get(); }
// public interface Provider<T> extends First<T>, Second<T> {}
// ===== file: classfiles/api/First.class =====
cafebabe00000034000a0700020100096170692f46697273740700040100
106a6176612f6c616e672f4f626a65637401000367657401001428294c6a
6176612f6c616e672f4f626a6563743b0100095369676e61747572650100
05282954543b0100283c543a4c6a6176612f6c616e672f4f626a6563743b
3e4c6a6176612f6c616e672f4f626a6563743b0601000100030000000000
010401000500060001000700000002000800010007000000020009
// ===== file: classfiles/api/Provider.class =====
cafebabe00000034000b07000201000c6170692f50726f76696465720700
040100106a6176612f6c616e672f4f626a6563740700060100096170692f
466972737407000801000a6170692f5365636f6e640100095369676e6174
7572650100493c543a4c6a6176612f6c616e672f4f626a6563743b3e4c6a
6176612f6c616e672f4f626a6563743b4c6170692f46697273743c54543b
3e3b4c6170692f5365636f6e643c54543b3e3b0601000100030002000500
07000000000001000900000002000a
// ===== file: classfiles/api/Second.class =====
cafebabe00000034000a07000201000a6170692f5365636f6e6407000401
00106a6176612f6c616e672f4f626a65637401000367657401001428294c
6a6176612f6c616e672f4f626a6563743b0100095369676e617475726501
0005282954543b0100283c543a4c6a6176612f6c616e672f4f626a656374
3b3e4c6a6176612f6c616e672f4f626a6563743b06010001000300000000
00010401000500060001000700000002000800010007000000020009
// ===== file: SourceProvider.java =====
package source;
public interface SourceProvider<T> extends api.First<T>, api.Second<T> {}
// ===== file: Alias.kt =====
package aliases
typealias Factory<T> = api.Provider<T>
// ===== file: Caller.kt =====
import api.Provider
import aliases.Factory
import source.SourceProvider as ImportedProvider
import java.util.function.Supplier

fun interface KotlinFactory<T> { fun create(): T }
typealias LocalFactory<T> = KotlinFactory<T>
fun number(): Int = 5
fun consume(vararg values: Any) {}
fun use() {
    consume(Provider { 5 }, Provider { listOf("value") })
    val source = ImportedProvider { 5 }
    val explicit = Provider<Int> { 5 }
    val expected: Provider<Int> = Provider { 5 }
    val qualified = api.Provider { 5 }
    val alias = Factory { 5 }
    val binary = Supplier { 5 }
    val reference = Provider(::number)
    val sourceReference = ImportedProvider(::number)
    val kotlin = KotlinFactory { 5 }
    val localAlias = LocalFactory { 5 }
}
