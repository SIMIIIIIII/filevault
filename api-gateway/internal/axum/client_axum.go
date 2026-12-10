package axum

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"path/filepath"
	"time"

	"github.com/SIMIIIII/api-gateway/filevault"
	"github.com/SIMIIIII/api-gateway/internal/tlsconf"
	"google.golang.org/protobuf/encoding/protojson"
)

type ClientFileVaultAxum struct {
	token           string
	conn            http.Client
	maxResponseSize uint64
	addres          string
}

func Connect(addr string, opts tlsconf.Options) (*ClientFileVaultAxum, error) {
	tlsConfig, err := opts.Config()
	if err != nil {
		return nil, err
	}

	transport := &http.Transport{
		TLSClientConfig:       tlsConfig,
		ResponseHeaderTimeout: 30 * time.Second,
	}

	// No global Client.Timeout: it would cut large transfers; the context bounds each call.
	return &ClientFileVaultAxum{
		conn:            http.Client{Transport: transport},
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
	ctx context.Context, method, link string, body io.Reader, contentType string, protected bool,
) (*http.Response, error) {
	req, err := http.NewRequestWithContext(
		ctx, method, client.addres+link, body,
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

	resp, err := client.send(ctx, http.MethodGet, "list", bytes.NewReader(body), "application/json", true)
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

	resp, err := client.send(ctx, http.MethodGet, "health", bytes.NewReader(body), "application/json", false)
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

	resp, err := client.send(ctx, http.MethodPost, "auth/login", bytes.NewReader(body), "application/json", false)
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

	resp, err := client.send(ctx, http.MethodPost, "auth/log_with_token", bytes.NewReader(body), "application/json", false)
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

	resp, err := client.send(ctx, http.MethodPost, "auth/register", bytes.NewReader(body), "application/json", false)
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

// Upload streams r as a multipart body; r must provide exactly size bytes.
func (client *ClientFileVaultAxum) Upload(
	ctx context.Context,
	nom string,
	r io.Reader,
	size int64) (*filevault.UploadResponse, error) {

	if size < 0 || uint64(size) > client.maxResponseSize {
		return nil, fmt.Errorf("File too long")
	}

	pr, pw := io.Pipe()
	writer := multipart.NewWriter(pw)
	go func() {
		part, err := writer.CreateFormFile("file", filepath.Base(nom))
		if err == nil {
			var n int64
			n, err = io.Copy(part, io.LimitReader(r, size+1))
			if err == nil && n != size {
				err = fmt.Errorf("input size %d differs from the announced size %d", n, size)
			}
		}
		if err == nil {
			err = writer.Close()
		}
		pw.CloseWithError(err)
	}()

	resp, err := client.send(ctx, http.MethodPost, "", pr, writer.FormDataContentType(), true)
	if err != nil {
		pr.CloseWithError(err)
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

func (client *ClientFileVaultAxum) Download(ctx context.Context, fileID int64, w io.Writer) error {
	path := fmt.Sprintf("files/%d", fileID)

	resp, err := client.send(ctx, http.MethodGet, path, nil, "", true)
	if err != nil {
		return err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("server returned %s", resp.Status)
	}
	if resp.ContentLength > int64(client.maxResponseSize) {
		return fmt.Errorf("file exceeds maximum download size")
	}

	hasher := tlsconf.NewHasher()
	n, err := io.Copy(hasher.Writer(w), io.LimitReader(resp.Body, int64(client.maxResponseSize)+1))
	if err != nil {
		return fmt.Errorf("read file: %w", err)
	}
	if uint64(n) > client.maxResponseSize {
		return fmt.Errorf("file exceeds maximum download size")
	}
	if resp.ContentLength >= 0 && n != resp.ContentLength {
		return fmt.Errorf("incomplete download: %d of %d bytes", n, resp.ContentLength)
	}

	return hasher.Verify(resp.Header.Get("X-Content-SHA256"))
}
