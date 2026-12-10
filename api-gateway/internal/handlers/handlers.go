package handlers

import (
	"bufio"
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"golang.org/x/term"
)

func prompt(reader *bufio.Reader, label string) string {
	fmt.Print(label)
	line, _ := reader.ReadString('\n')
	return strings.TrimSpace(line)
}

// promptPassword reads a password without echoing it when stdin is a terminal.
func promptPassword(reader *bufio.Reader, label string) (string, error) {
	fd := int(os.Stdin.Fd())
	if !term.IsTerminal(fd) {
		return prompt(reader, label), nil
	}

	fmt.Print(label)
	password, err := term.ReadPassword(fd)
	fmt.Println()
	if err != nil {
		return "", fmt.Errorf("read password: %w", err)
	}
	return string(password), nil
}

// ShortHash truncates a hash for display without panicking on short or empty values.
func ShortHash(hash string) string {
	if len(hash) <= 16 {
		return hash
	}
	return hash[:16] + "..."
}

func Login(ctx context.Context, reader *bufio.Reader, client *Client) error {
	email := prompt(reader, "email> ")
	password, err := promptPassword(reader, "Password> ")
	if err != nil {
		return err
	}

	token, err := client.Login(ctx, email, password)
	if err != nil {
		return err
	}

	client.token = token
	fmt.Println("You're connected to FileDrop!!!")

	return nil
}

func Register(ctx context.Context, reader *bufio.Reader, client *Client) error {
	username := prompt(reader, "username> ")
	fullname := prompt(reader, "fullname> ")
	email := prompt(reader, "email> ")
	password, err := promptPassword(reader, "password> ")
	if err != nil {
		return err
	}

	token, err := client.Register(ctx, username, fullname, email, password)
	if err != nil {
		return err
	}

	client.token = token
	fmt.Println("You're connected to FileDrop!!!")

	return nil
}

func List(ctx context.Context, reader *bufio.Reader, client *Client) error {
	page := int32(1)
	if pageStr := prompt(reader, "page (default 1)> "); pageStr != "" {
		if p, err := strconv.ParseInt(pageStr, 10, 32); err == nil {
			page = int32(p)
		}
	}

	limit := int32(20)
	if limitStr := prompt(reader, "limit (default 20)> "); limitStr != "" {
		if l, err := strconv.ParseInt(limitStr, 10, 32); err == nil {
			limit = int32(l)
		}
	}

	listFiles, err := client.List(ctx, page, limit)
	if err != nil {
		return err
	}

	fmt.Printf("\nTotal files: %d\n", listFiles.Total)
	fmt.Println("\n--- Files ---")
	for _, file := range listFiles.Files {
		fmt.Printf("ID: %d | Name: %s | Size: %d bytes | SHA256: %s\n",
			file.Id, file.Name, file.Size, ShortHash(file.Sha256))
	}

	return nil
}

func Upload(ctx context.Context, reader *bufio.Reader, client *Client) error {
	filePath := prompt(reader, "file path> ")

	file, err := os.Open(filePath)
	if err != nil {
		return fmt.Errorf("failed to open file: %w", err)
	}
	defer file.Close()

	info, err := file.Stat()
	if err != nil {
		return fmt.Errorf("failed to stat file: %w", err)
	}
	if !info.Mode().IsRegular() {
		return fmt.Errorf("%s is not a regular file", filePath)
	}

	resp, err := client.Upload(ctx, filePath, file, info.Size())
	if err != nil {
		return err
	}

	fmt.Printf("Upload successful! File ID: %d\n", resp.Id)
	return nil
}

func Delete(ctx context.Context, reader *bufio.Reader, client *Client) error {
	fileID, err := strconv.ParseInt(prompt(reader, "file id> "), 10, 64)
	if err != nil {
		return fmt.Errorf("invalid file id: %w", err)
	}

	if err := client.Delete(ctx, fileID); err != nil {
		return err
	}

	fmt.Println("File deleted successfully!")
	return nil
}

func Download(ctx context.Context, reader *bufio.Reader, client *Client) error {
	fileID, err := strconv.ParseInt(prompt(reader, "file id> "), 10, 64)
	if err != nil {
		return fmt.Errorf("invalid file id: %w", err)
	}
	outputPath := prompt(reader, "output file path> ")

	// Write to a temporary file so a failed or corrupted download never replaces the target.
	tmp, err := os.CreateTemp(filepath.Dir(outputPath), ".filedrop-*")
	if err != nil {
		return fmt.Errorf("failed to create output file: %w", err)
	}
	defer os.Remove(tmp.Name())

	if err := client.Download(ctx, fileID, tmp); err != nil {
		tmp.Close()
		return err
	}
	size, err := tmp.Seek(0, 1)
	if err != nil {
		tmp.Close()
		return fmt.Errorf("failed to write file: %w", err)
	}
	if err := tmp.Close(); err != nil {
		return fmt.Errorf("failed to write file: %w", err)
	}
	if err := os.Chmod(tmp.Name(), 0o644); err != nil {
		return fmt.Errorf("failed to write file: %w", err)
	}
	if err := os.Rename(tmp.Name(), outputPath); err != nil {
		return fmt.Errorf("failed to write file: %w", err)
	}

	fmt.Printf("File downloaded successfully and SHA-256 verified! (%d bytes)\n", size)
	return nil
}
