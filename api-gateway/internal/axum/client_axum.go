package axum

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"os"
	"path/filepath"
	"time"

	"github.com/SIMIIIII/api-gateway/filevault"
	"google.golang.org/protobuf/encoding/protojson"
)

type ClientFileVaultAxum struct {
	token           string
	conn            http.Client
	maxResponseSize uint64
	addres          string
}

func Connect(addr string, caFile string) (*ClientFileVaultAxum, error) {
	caPEM, err := os.ReadFile(caFile)
	if err != nil {
		return nil, fmt.Errorf("read CA certificate: %w", err)
	}

	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(caPEM) {
		return nil, fmt.Errorf("invalid CA certificate")
	}

	cert, err := tls.LoadX509KeyPair(
		"../pki/client/client.crt",
		"../pki/client/client.key",
	)
	if err != nil {
		return nil, fmt.Errorf("load client certificate: %w", err)
	}

	transport := &http.Transport{
		TLSClientConfig: &tls.Config{
			RootCAs:      roots,
			Certificates: []tls.Certificate{cert},
			MinVersion:   tls.VersionTLS12,
		},
	}

	return &ClientFileVaultAxum{
		conn:            http.Client{Transport: transport, Timeout: 30 * time.Second},
		maxResponseSize: 100 * 1024 * 1024,
		addres:          "https://" + addr + "/",
	}, nil
}

// GetToken returns the stored authentication token
func (client *ClientFileVaultAxum) GetToken() (string, error) {
	if client.token == "" {
		return "", fmt.Errorf("no token stored - please login first")
	}
	return client.token, nil
}

func (client *ClientFileVaultAxum) SetToken(token string) {
	client.token = token
}

func (client *ClientFileVaultAxum) InvalidateToken() error {
	client.token = ""
	return nil
}

func (client *ClientFileVaultAxum) send(
	ctx context.Context, method, link string, body []byte, contentType string, protected bool,
) (*http.Response, error) {
	req, err := http.NewRequestWithContext(
		ctx, method, client.addres+link, bytes.NewReader(body),
	)
	if err != nil {
		return nil, fmt.Errorf("create request: %w", err)
	}

	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	if protected {
		token, err := client.GetToken()
		if err != nil {
			return nil, err
		}
		req.Header.Set("Authorization", "Bearer "+token)
	}

	resp, err := client.conn.Do(req)
	if err != nil {
		return nil, fmt.Errorf("send request: %w", err)
	}
	return resp, nil
}

func (client *ClientFileVaultAxum) List(ctx context.Context,
	page int32,
	limit int32) (*filevault.ListResponse, error) {

	request := &filevault.ListRequest{Page: page, Limit: limit}

	body, err := (protojson.MarshalOptions{
		UseProtoNames:   true,
		EmitUnpopulated: true,
	}).Marshal(request)
	if err != nil {
		return nil, fmt.Errorf("encode request: %w", err)
	}

	resp, err := client.send(ctx, http.MethodGet, "list", body, "application/json", true)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("server returned %s", resp.Status)
	}

	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return nil, fmt.Errorf("read response: %w", err)
	}

	var result filevault.ListResponse
	if err := protojson.Unmarshal(data, &result); err != nil {
		return nil, fmt.Errorf("decode response: %w", err)
	}

	return &result, nil

}

func (client *ClientFileVaultAxum) Healthy(ctx context.Context) (string, error) {
	request := &filevault.HealthyRequest{}
	body, err := (protojson.MarshalOptions{
		UseProtoNames:   true,
		EmitUnpopulated: true,
	}).Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encode request: %w", err)
	}

	resp, err := client.send(ctx, http.MethodGet, "health", body, "application/json", false)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("server returned %s", resp.Status)
	}

	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return "", fmt.Errorf("read response: %w", err)
	}

	var result filevault.HealthyResponse
	if err := protojson.Unmarshal(data, &result); err != nil {
		return "", fmt.Errorf("decode response: %w", err)
	}

	return result.Message, nil
}

func (client *ClientFileVaultAxum) Login(ctx context.Context, email string, password string) (string, error) {
	request := &filevault.LoginRequest{Email: email, Password: password}

	body, err := (protojson.MarshalOptions{
		UseProtoNames:   true,
		EmitUnpopulated: true,
	}).Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encode request: %w", err)
	}

	resp, err := client.send(ctx, http.MethodPost, "auth/login", body, "application/json", false)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("server returned %s", resp.Status)
	}

	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return "", fmt.Errorf("read response: %w", err)
	}

	var result filevault.LoginResponse
	if err := protojson.Unmarshal(data, &result); err != nil {
		return "", fmt.Errorf("decode response: %w", err)
	}

	client.token = result.Token

	return result.Token, nil
}

func (client *ClientFileVaultAxum) LoginWithToken(ctx context.Context) (string, error) {
	if client.token == "" {
		return "", fmt.Errorf("no token stored - please log in first")
	}

	request := &filevault.LogWithTokenRequest{Token: client.token}

	body, err := (protojson.MarshalOptions{
		UseProtoNames:   true,
		EmitUnpopulated: true,
	}).Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encode request: %w", err)
	}

	resp, err := client.send(ctx, http.MethodPost, "auth/log_with_token", body, "application/json", false)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("server returned %s", resp.Status)
	}

	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return "", fmt.Errorf("read response: %w", err)
	}

	var result filevault.LoginResponse
	if err := protojson.Unmarshal(data, &result); err != nil {
		return "", fmt.Errorf("decode response: %w", err)
	}

	client.token = result.Token

	return result.Token, nil
}

// Register creates a new user account
func (client *ClientFileVaultAxum) Register(
	ctx context.Context,
	username string,
	fullname string,
	email string,
	password string) (string, error) {
	request := &filevault.RegisterRequest{Username: username, Fullname: fullname, Email: email, Password: password}

	body, err := (protojson.MarshalOptions{
		UseProtoNames:   true,
		EmitUnpopulated: true,
	}).Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encode request: %w", err)
	}

	resp, err := client.send(ctx, http.MethodPost, "auth/register", body, "application/json", false)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("server returned %s", resp.Status)
	}

	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return "", fmt.Errorf("read response: %w", err)
	}

	var result filevault.RegisterResponse
	if err := protojson.Unmarshal(data, &result); err != nil {
		return "", fmt.Errorf("decode response: %w", err)
	}

	client.token = result.Token

	return result.Token, nil
}

func (client *ClientFileVaultAxum) Delete(ctx context.Context, fileID int64) error {
	path := fmt.Sprintf("files/%d", fileID)

	resp, err := client.send(ctx, http.MethodDelete, path, nil, "", true)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("server returned %s", resp.Status)
	}

	data, err := io.ReadAll(resp.Body)
	if err != nil {
		return fmt.Errorf("read response: %w", err)
	}

	var result filevault.DeleteResponse
	if err := protojson.Unmarshal(data, &result); err != nil {
		return fmt.Errorf("decode response: %w", err)
	}

	if result.Status != filevault.Status_DONE {
		return fmt.Errorf("échec de la suppression : %s", result.Message)
	}

	return nil
}

func (client *ClientFileVaultAxum) Upload(
	ctx context.Context,
	nom string,
	data []byte) (*filevault.UploadResponse, error) {

	if len(data) > int(client.maxResponseSize) {
		return nil, fmt.Errorf("File too long")
	}

	var body bytes.Buffer
	writer := multipart.NewWriter(&body)
	part, err := writer.CreateFormFile("file", filepath.Base(nom))
	if err != nil {
		return nil, fmt.Errorf("create file part: %w", err)
	}
	if _, err := part.Write(data); err != nil {
		return nil, fmt.Errorf("write file part: %w", err)
	}
	if err := writer.Close(); err != nil {
		return nil, fmt.Errorf("finish multipart request: %w", err)
	}
	resp, err := client.send(ctx, http.MethodPost, "", body.Bytes(), writer.FormDataContentType(), true)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusCreated {
		return nil, fmt.Errorf("server returned %s", resp.Status)
	}

	resp_data, err := io.ReadAll(resp.Body)
	if err != nil {
		return nil, fmt.Errorf("read response: %w", err)
	}

	var result filevault.UploadResponse
	if err := protojson.Unmarshal(resp_data, &result); err != nil {
		return nil, fmt.Errorf("decode response: %w", err)
	}
	return &result, nil
}

// Download downloads a file from the server (server-streaming)
func (client *ClientFileVaultAxum) Download(ctx context.Context, fileID int64) ([]byte, error) {
	path := fmt.Sprintf("files/%d", fileID)

	resp, err := client.send(ctx, http.MethodGet, path, nil, "", true)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("server returned %s", resp.Status)
	}

	// Available metadata: resp.ContentLength and resp.Header.Get("Content-Type").
	data, err := io.ReadAll(io.LimitReader(resp.Body, int64(client.maxResponseSize)+1))
	if err != nil {
		return nil, fmt.Errorf("read file: %w", err)
	}
	if uint64(len(data)) > client.maxResponseSize {
		return nil, fmt.Errorf("file exceeds maximum download size")
	}
	return data, nil
}
