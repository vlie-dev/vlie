;;; vlie.el --- Java and Kotlin language server support -*- lexical-binding: t; -*-
;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0


(require 'cl-lib)
(require 'project)
(require 'seq)
(require 'subr-x)

(defconst vlie-modes '(java-mode java-ts-mode kotlin-mode kotlin-ts-mode))

(defgroup vlie nil "Java and Kotlin with the Vlie language server." :group 'tools)

;; What the server's semantic tokens have beyond LSP 3.17.  Customize these
;; faces, or let a theme set them, to override the inherited defaults.
(defface vlie-label-face '((t (:inherit font-lock-constant-face)))
  "Face for a statement or Kotlin label." :group 'vlie)
(defface vlie-smart-cast-face '((t (:inherit font-lock-type-face)))
  "Face for a use whose type a smart cast narrows." :group 'vlie)
(defface vlie-mutable-face '((t (:inherit underline)))
  "Face for a `var' or a reassigned Java local." :group 'vlie)
(defface vlie-extension-face '((t (:inherit font-lock-function-name-face)))
  "Face for a Kotlin extension." :group 'vlie)
(defface vlie-nullable-face '((t (:inherit italic)))
  "Face for a use of a nullable value." :group 'vlie)
(defface vlie-platform-type-face '((t (:inherit italic)))
  "Face for a use of a Java platform value." :group 'vlie)

(defconst vlie-semantic-token-types '(("label" . vlie-label-face))
  "The token types beyond LSP 3.17, with their faces.")

(defconst vlie-semantic-token-modifiers
  '(("smartCast" . vlie-smart-cast-face)
    ("mutable" . vlie-mutable-face)
    ("extension" . vlie-extension-face)
    ("nullable" . vlie-nullable-face)
    ("platformType" . vlie-platform-type-face))
  "The Vlie token modifiers, with their faces.")

(defun vlie--read-option (title label default)
  "Ask for the value LABEL of the refactoring TITLE, starting with DEFAULT.
Return nil when the user quits, which tells the server to stop."
  (condition-case nil
      (read-string (format "%s: %s: " title label) default)
    (quit nil)))

(with-eval-after-load 'lsp-mode
  (lsp-register-client
   (make-lsp-client :new-connection (lsp-stdio-connection '("vlie" "lsp"))
                    :major-modes vlie-modes :server-id 'vlie
                    :custom-capabilities '((experimental . ((vlieInputRequest . t))))
                    :request-handlers
                    (let ((handlers (make-hash-table :test 'equal)))
                      (puthash "vlie/inputRequest"
                               (lambda (_workspace params)
                                 (vlie--read-option (lsp-get params :title)
                                                    (lsp-get params :label)
                                                    (lsp-get params :default)))
                               handlers)
                      handlers)
                    :semantic-tokens-faces-overrides
                    (list :types vlie-semantic-token-types
                          :modifiers vlie-semantic-token-modifiers))))

(with-eval-after-load 'eglot
  ;; A class of its own, so the capability is declared to Vlie alone.
  (defclass vlie-eglot-server (eglot-lsp-server) ())
  (cl-defmethod eglot-client-capabilities :around ((_server vlie-eglot-server))
    (plist-put (cl-call-next-method) :experimental '(:vlieInputRequest t)))
  (cl-defmethod eglot-handle-request
    ((_server vlie-eglot-server) (_method (eql vlie/inputRequest))
     &key title label default &allow-other-keys)
    (vlie--read-option title label default))
  (add-to-list 'eglot-server-programs
               (cons vlie-modes '(vlie-eglot-server "vlie" "lsp")))
  ;; Eglot has semantic tokens from 1.20.  It declares the names these
  ;; lists hold and paints each with `eglot-semantic-NAME'.
  (when (boundp 'eglot-semantic-token-modifiers)
    (pcase-dolist (`(,option . ,names)
                   (list (cons 'eglot-semantic-token-types vlie-semantic-token-types)
                         (cons 'eglot-semantic-token-modifiers
                               vlie-semantic-token-modifiers)))
      (pcase-dolist (`(,name . ,parent) names)
        (let ((face (intern (format "eglot-semantic-%s" name))))
          (unless (facep face)
            (custom-declare-face face `((t (:inherit ,parent)))
                                 (format "Face for the `%s' semantic token." name)
                                 :group 'vlie)))
        (add-to-list option name)))))

;;;###autoload
(defun vlie-restart ()
  "Restart the Vlie language server for the current buffer."
  (interactive)
  (cond
   ((and (memq major-mode vlie-modes)
         (fboundp 'eglot-managed-p)
         (eglot-managed-p))
    (eglot-reconnect (eglot-current-server)))
   ((bound-and-true-p lsp-mode)
    (when-let ((workspace (seq-find
                           (lambda (ws) (eq (lsp--workspace-server-id ws) 'vlie))
                           (lsp-workspaces))))
      (lsp-workspace-restart workspace)))))

;;;###autoload
(defun vlie-sync ()
  "Run vlie sync at the project root and restart the active client on success."
  (interactive)
  (let ((default-directory (project-root (project-current t)))
        (origin (current-buffer)))
    (make-process
     :name "vlie-sync" :buffer (get-buffer-create "*vlie-sync*")
     :command '("vlie" "sync")
     :sentinel
     (lambda (process _event)
       (when (memq (process-status process) '(exit signal))
         (if (not (zerop (process-exit-status process)))
             (display-buffer (process-buffer process))
           (when (buffer-live-p origin)
             (with-current-buffer origin
               (vlie-restart)))))))))

(provide 'vlie)
;;; vlie.el ends here
