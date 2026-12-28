//! verdict: kotlinc 2.4.20 accept h=34ac9d7c76167c3a
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Server { fun apiBuilder(action: Runnable) { action.run() } }
class Widget
fun get(path: String, handler: () -> Unit) { handler() }
fun get(path: String, widget: Widget) {}
fun load(server: Server) = server.apiBuilder {
    val users = mutableListOf("John")
    get("/users") { users.add("Mary") }
    get("/widget", Widget())
}
