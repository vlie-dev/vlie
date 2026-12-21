;;; vlie.el --- Java and Kotlin language server support -*- lexical-binding: t; -*-
;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0


(require 'project)
(require 'seq)
(require 'subr-x)

(defconst vlie-modes '(java-mode java-ts-mode kotlin-mode kotlin-ts-mode))

(with-eval-after-load 'lsp-mode
  (lsp-register-client
   (make-lsp-client :new-connection (lsp-stdio-connection '("vlie" "lsp"))
                    :major-modes vlie-modes :server-id 'vlie)))

(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs (cons vlie-modes '("vlie" "lsp"))))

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
