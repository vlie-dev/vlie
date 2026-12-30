//! cst: full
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
