# Namespace - only for K8s environments (staging, prod)
resource "kubernetes_namespace_v1" "filevault" {
  count = var.environment != "dev" ? 1 : 0
  metadata {
    name   = "filevault"
    labels = local.common_labels
  }
}

# PersistentVolumeClaim for uploads - only for K8s
resource "kubernetes_persistent_volume_claim_v1" "uploads" {
  count = var.environment != "dev" ? 1 : 0
  metadata {
    name      = "filevault-files"
    namespace = kubernetes_namespace_v1.filevault[0].metadata[0].name
  }
  spec {
    access_modes       = ["ReadWriteOnce"]
    storage_class_name = "local-path"
    resources {
      requests = {
        storage = "10Gi"
      }
    }
  }
}

# Secret applicatif 
resource "random_password" "db" {
  count   = var.environment != "dev" ? 1 : 0
  length  = 32
  special = false
}

resource "random_password" "jwt" {
  count   = var.environment != "dev" ? 1 : 0
  length  = 64
  special = true
}

# Secrets consumed by the Helm chart (names and keys match charts/filevault/values.yaml)
resource "kubernetes_secret_v1" "database" {
  count = var.environment != "dev" ? 1 : 0
  metadata {
    name      = "db-url"
    namespace = kubernetes_namespace_v1.filevault[0].metadata[0].name
  }
  data = {
    "DATABASE_URL" = "postgresql://filevault:${random_password.db[0].result}@postgres/filevault"
  }
}

resource "kubernetes_secret_v1" "jwt" {
  count = var.environment != "dev" ? 1 : 0
  metadata {
    name      = "jwt-secret"
    namespace = kubernetes_namespace_v1.filevault[0].metadata[0].name
  }
  data = {
    "JWT_SECRET" = random_password.jwt[0].result
  }
}

# Only ca.crt, server.crt and server.key: never the CA or client private keys.
resource "kubernetes_secret_v1" "pki" {
  count = var.environment != "dev" ? 1 : 0
  metadata {
    name      = "filevault-pki"
    namespace = kubernetes_namespace_v1.filevault[0].metadata[0].name
  }
  data = {
    "ca.crt"     = file("${path.module}/../pki/ca/ca.crt")
    "server.crt" = file("${path.module}/../pki/server/server.crt")
    "server.key" = file("${path.module}/../pki/server/server.key")
  }
}

# ConfigMap
resource "kubernetes_config_map_v1" "config" {
  count = var.environment != "dev" ? 1 : 0
  metadata {
    name      = "filevault-config"
    namespace = kubernetes_namespace_v1.filevault[0].metadata[0].name
  }
  data = {
    "log-level"       = var.environment == "prod" ? "info" : "debug"
    "max-upload-size" = "5368709120"
  }
}

# Ingress
resource "kubernetes_ingress_v1" "filevault" {
  count = var.environment != "dev" ? 1 : 0
  metadata {
    name      = "filevault-ingress"
    namespace = kubernetes_namespace_v1.filevault[0].metadata[0].name
    annotations = {
      # Passthrough: the server does the mTLS handshake (controller needs --enable-ssl-passthrough)
      "nginx.ingress.kubernetes.io/ssl-passthrough" = "true"
    }
  }
  spec {
    ingress_class_name = "nginx"
    rule {
      host = var.domain
      http {
        path {
          path      = "/"
          path_type = "Prefix"
          backend {
            service {
              name = "filevault-filevault" # Service created by the Helm release
              port { number = 8082 }
            }
          }
        }
      }
    }
  }
  depends_on = [helm_release.filevault]
}
