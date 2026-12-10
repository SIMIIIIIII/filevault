package handlers

import (
	"context"
	"fmt"

	"github.com/SIMIIIII/api-gateway/filevault"
	"github.com/SIMIIIII/api-gateway/internal/axum"
	grpc "github.com/SIMIIIII/api-gateway/internal/grpc"
	tcp "github.com/SIMIIIII/api-gateway/internal/tcp"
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

func CreateClient(transferMode string, addres string) (*Client, error) {
	switch transferMode {
	case "grpc":
		client, err := grpc.Connect(addres, "../pki/ca/ca.crt", "../pki/client/client.crt", "../pki/client/client.key")
		if err != nil {
			fmt.Print("Error: ", err)
			return nil, err
		}
		return &Client{transfertMode: GRPC, grcp_client: *client}, nil

	case "tcp":
		client, err := tcp.Connect(addres, "../pki/ca/ca.crt")
		if err != nil {
			fmt.Print("Error: ", err)
			return nil, err
		}
		return &Client{transfertMode: TCP, tcp_client: *client}, nil

	case "axum":
		client, err := axum.Connect(addres, "../pki/ca/ca.crt")
		if err != nil {
			fmt.Print("Error: ", err)
			return nil, err
		}
		return &Client{transfertMode: AXUM, axum_client: *client}, nil
	}

	return nil, fmt.Errorf("Incorrect transfert mode\n")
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
		return client.grcp_client.Login(context.Background(), email, password)
	case TCP:
		return client.tcp_client.Login(context.Background(), email, password)
	case AXUM:
		return client.axum_client.Login(context.Background(), email, password)
	}
	return "", fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) LoginWithToken(ctx context.Context) (string, error) {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.LoginWithToken(context.Background())
	case TCP:
		return client.tcp_client.LoginWithToken(context.Background())
	case AXUM:
		return client.axum_client.LoginWithToken(context.Background())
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
		return client.grcp_client.Register(context.Background(), username, fullname, email, password)
	case TCP:
		return client.tcp_client.Register(context.Background(), username, fullname, email, password)
	case AXUM:
		return client.axum_client.Register(context.Background(), username, fullname, email, password)
	}
	return "", fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) List(ctx context.Context,
	page int32,
	limit int32) (*filevault.ListResponse, error) {

	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.List(context.Background(), page, limit)
	case TCP:
		return client.tcp_client.List(context.Background(), page, limit)
	case AXUM:
		return client.axum_client.List(context.Background(), page, limit)
	}
	return nil, fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Healthy(ctx context.Context) (string, error) {

	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Healthy(context.Background())
	case TCP:
		return client.tcp_client.Healthy(context.Background())
	case AXUM:
		return client.axum_client.Healthy(context.Background())
	}
	return "", fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Delete(ctx context.Context, fileID int64) error {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Delete(context.Background(), fileID)
	case TCP:
		return client.tcp_client.Delete(context.Background(), fileID)
	case AXUM:
		return client.axum_client.Delete(context.Background(), fileID)
	}
	return fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Upload(
	ctx context.Context,
	nom string,
	data []byte) (*filevault.UploadResponse, error) {

	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Upload(context.Background(), nom, data)
	case TCP:
		return client.tcp_client.Upload(context.Background(), nom, data)
	case AXUM:
		return client.axum_client.Upload(context.Background(), nom, data)
	}
	return nil, fmt.Errorf("Incorrect transfer mode")
}

func (client *Client) Download(ctx context.Context, fileID int64) ([]byte, error) {
	switch client.transfertMode {
	case GRPC:
		return client.grcp_client.Download(context.Background(), fileID)
	case TCP:
		return client.tcp_client.Download(context.Background(), fileID)
	case AXUM:
		return client.axum_client.Download(context.Background(), fileID)
	}
	return nil, fmt.Errorf("Incorrect transfer mode")
}
