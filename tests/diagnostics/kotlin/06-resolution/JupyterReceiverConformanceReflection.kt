//! verdict: kotlinc 2.5.0 accept h=69600b2c5e711f0b
//! language-version: 2.4
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
interface JsonElement
class JsonObject : JsonElement

data class RawMessage(val header: JsonObject, val parentHeader: JsonObject?, val metadata: JsonElement?, val content: JsonObject)
private val messagePartProperties = listOf(RawMessage::header, RawMessage::parentHeader, RawMessage::metadata, RawMessage::content)
fun message(msg: RawMessage): List<ByteArray> = buildList {
    val signable = messagePartProperties.map { prop -> prop.get(msg)?.let { it.toString().toByteArray() } ?: byteArrayOf() }
    addAll(signable)
}
