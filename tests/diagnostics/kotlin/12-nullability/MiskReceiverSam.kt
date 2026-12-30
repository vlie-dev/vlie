//! verdict: kotlinc 2.5.0 reject h=7f4a67e0c85ffbdf ARGUMENT_TYPE_MISMATCH@41:60 ARGUMENT_TYPE_MISMATCH@42:65 ARGUMENT_TYPE_MISMATCH@43:67
//! language-version: 2.3
//! api-version: 2.3
//! tests: K12001 generic-sam-return-retains-nullable-bounds
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Compiled with javac --release 8 from:
// package samlib;
// public class Response<T> {
//     public T get() { return null; }
// }
// ===== file: classfiles/samlib/Response.class =====
cafebabe0000003400120a000200030700040c000500060100106a617661
2f6c616e672f4f626a6563740100063c696e69743e010003282956070008
01000f73616d6c69622f526573706f6e7365010004436f646501000f4c69
6e654e756d6265725461626c6501000367657401001428294c6a6176612f
6c616e672f4f626a6563743b0100095369676e6174757265010005282954
543b0100283c543a4c6a6176612f6c616e672f4f626a6563743b3e4c6a61
76612f6c616e672f4f626a6563743b01000a536f7572636546696c650100
0d526573706f6e73652e6a61766100210007000200000000000200010005
0006000100090000001d00010001000000052ab70001b100000001000a00
0000060001000000020001000b000c000200090000001a00010001000000
0201b000000001000a00000006000100000003000d00000002000e000200
0d00000002000f0010000000020011
// ===== file: Use.kt =====
import java.util.function.Supplier
import java.util.function.Function
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executor
import samlib.Response

fun counter(response: Response<Long>): Supplier<Long> = Supplier { response.get() }
fun exists(response: Response<Boolean>): Supplier<Boolean> = Supplier { response.get() }
fun score(response: Response<Double>): Supplier<Double?> = Supplier { response.get() }
fun command(response: Response<String>): Supplier<Unit> = Supplier { response.get() }
fun <T> generic(value: T): Supplier<T> = Supplier { value }
fun <T> throughResponse(response: Response<T>): Supplier<T> = Supplier { response.get() }
fun <T : Any> nonnull(value: T): Supplier<T> = Supplier { value }
inline fun <A, B> CompletableFuture<A>.mapAsync(executor: Executor, crossinline f: (A) -> B): CompletableFuture<B> = thenApplyAsync(Function { f(it) }, executor) //~ K46001
fun invalid(value: String?): Supplier<String> = Supplier { value } //~ K12001
fun <T : Any> invalidBound(value: T?): Supplier<T> = Supplier { value } //~ K12001
fun <T> invalidDefinite(value: T): Supplier<T & Any> = Supplier { value } //~ K12001
