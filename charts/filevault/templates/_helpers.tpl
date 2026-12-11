{{/*
Expand the name of the chart.
*/}}
{{- define "filevault.name" -}}
{{- .Chart.Name | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/*
Create a default fully qualified app name.
*/}}
{{- define "filevault.fullname" -}}
{{- printf "%s-%s" .Release.Name .Chart.Name | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/*
Create chart name and version as used by the chart label.
*/}}
{{- define "filevault.chart" -}}
{{- printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/*
Common labels
*/}}
{{- define "filevault.labels" -}}
helm.sh/chart: {{ .Chart.Name }}-{{ .Chart.Version }}
app.kubernetes.io/name: {{ .Chart.Name }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end }}

{{/*
Selector labels
*/}}
{{- define "filevault.selectorLabels" -}}
app.kubernetes.io/name: {{ .Chart.Name }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{/*
Server mode (tcp | grpc | axum) and the container port that goes with it.
*/}}
{{- define "filevault.mode" -}}
{{- if not (has .Values.mode (list "tcp" "grpc" "axum")) -}}
{{- fail (printf "mode must be one of tcp, grpc, axum (got %q)" (toString .Values.mode)) -}}
{{- end -}}
{{- .Values.mode -}}
{{- end }}

{{- define "filevault.port" -}}
{{- index .Values.ports (include "filevault.mode" .) -}}
{{- end }}
