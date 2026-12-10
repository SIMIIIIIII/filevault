package handlers

import (
	"context"
	"fmt"
	"io"

	"github.com/SIMIIIII/api-gateway/filevault"
	"github.com/SIMIIIII/api-gateway/internal/axum"
	grpc "github.com/SIMIIIII/api-gateway/internal/grpc"
	tcp "github.com/SIMIIIII/api-gateway/internal/tcp"
	"github.com/SIMIIIII/api-gateway/internal/tlsconf"
)

type TransfertMode int

const (
	TCP TransfertMode = iota
	GRPC
	AXUM
)

type Client struct {
	transfertMode TransfertMode
	grcp_client   grpc.ClientFileVaultGrcp
	tcp_client    tcp.ClientFileVaultTcp
	axum_client   axum.ClientFileVaultAxum
	token         string
}

func CreateClient(ctx context.Context, transferMode string, addres string, opts tlsconf.Options) (*Client, error) {
	switch transferMode {
	case "grpc":
		client, err := grpc.Connect(addres, opts)
		if err != nil {
			return nil, err
		}
		return &Client{transfertMode: GRPC, grcp_client: *client}, nil

	case "tcp":
		client, err := tcp.Connect(ctx, addres, opts)
		if err != nil {
			return nil, err
		}
		return &Client{transfertMode: TCP, tcp_client: *client}, nil

	case "axum":
		client, err := axum.Connect(addres, opts)
		if err != nil {
			return nil, err
		}
		return &Client{transfertMode: AXUM, axum_client: *client}, nil
	}

	return nil, fmt.Errorf("incorrect transfert mode %q", transferMode)
}

// Close releases the underlying connection.
func (client *Client) Close() error {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Fermer()
	case TCP:
		return client.tcp_client.Close()
	}
	return nil
}

func (client *Client) GetToken() (string, error) {
	if client.token == "" {
		return "", fmt.Errorf("no token stored - please login first")
	}
	return client.token, nil
}

func (client *Client) SetToken(token string) {
	client.token = token
	switch client.transfertMode {
	case GRPC:
		client.grcp_client.SetToken(token)
	case TCP:
		client.tcp_client.SetToken(token)
	case AXUM:
		client.axum_client.SetToken(token)
	}
}

func (client *Client) Login(ctx context.Context, email string, password string) (string, error) {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Login(ctx, email, password)
	case TCP:
		return client.tcp_client.Login(ctx, email, password)
	case AXUM:
		return client.axum_client.Login(ctx, email, password)
	}
	return "", fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) LoginWithToken(ctx context.Context) (string, error) {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.LoginWithToken(ctx)
	case TCP:
		return client.tcp_client.LoginWithToken(ctx)
	case AXUM:
		return client.axum_client.LoginWithToken(ctx)
	}
	return "", fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Register(
	ctx context.Context,
	username string,
	fullname string,
	email string,
	password string) (string, error) {

	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Register(ctx, username, fullname, email, password)
	case TCP:
		return client.tcp_client.Register(ctx, username, fullname, email, password)
	case AXUM:
		return client.axum_client.Register(ctx, username, fullname, email, password)
	}
	return "", fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) List(ctx context.Context,
	page int32,
	limit int32) (*filevault.ListResponse, error) {

	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.List(ctx, page, limit)
	case TCP:
		return client.tcp_client.List(ctx, page, limit)
	case AXUM:
		return client.axum_client.List(ctx, page, limit)
	}
	return nil, fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Healthy(ctx context.Context) (string, error) {

	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Healthy(ctx)
	case TCP:
		return client.tcp_client.Healthy(ctx)
	case AXUM:
		return client.axum_client.Healthy(ctx)
	}
	return "", fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Delete(ctx context.Context, fileID int64) error {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Delete(ctx, fileID)
	case TCP:
		return client.tcp_client.Delete(ctx, fileID)
	case AXUM:
		return client.axum_client.Delete(ctx, fileID)
	}
	return fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Upload(
	ctx context.Context,
	nom string,
	r io.Reader,
	size int64) (*filevault.UploadResponse, error) {

	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Upload(ctx, nom, r, size)
	case TCP:
		return client.tcp_client.Upload(ctx, nom, r, size)
	case AXUM:
		return client.axum_client.Upload(ctx, nom, r, size)
	}
	return nil, fmt.Errorf("Incorrect transfer mode")
}

// Download writes the file into w; on error the content written to w must be discarded.
func (client *Client) Download(ctx context.Context, fileID int64, w io.Writer) error {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Download(ctx, fileID, w)
	case TCP:
		return client.tcp_client.Download(ctx, fileID, w)
	case AXUM:
		return client.axum_client.Download(ctx, fileID, w)
	}
	return fmt.Errorf("Incorrect transfer mode")
}
