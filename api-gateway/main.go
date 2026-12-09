package main

import (
	"bufio"
	"context"
	"flag"
	"fmt"
	"net"
	"os"
	"strings"

	"github.com/SIMIIIII/api-gateway/internal/handlers"
)

func main() {
	host := flag.String("host", "localhost", "Le host")
	port := flag.String("port", "8081", "le port")
	transfertMode := flag.String("t", "grpc", "transfert mode")
	flag.Parse()

	addr := net.JoinHostPort(*host, *port)

	client, err := handlers.CreateClient(*transfertMode, addr)
	if err != nil {
		fmt.Print("Error: ", err)
		os.Exit(1)
	}

	reader := bufio.NewReader(os.Stdin)

	for {
		fmt.Println("")
		fmt.Print("Filedrop> ")
		cmd, _ := reader.ReadString('\n')
		cmd = strings.TrimSpace(cmd)

		switch cmd {
		case "exit":
			os.Exit(0)
		case "login":
			if _, err := client.GetToken(); err == nil {
				if _, err := client.LoginWithToken(context.Background()); err == nil {
					fmt.Println("LOGGED IN")
					continue
				} else {
					fmt.Println("Token login failed, falling back to credentials:", err)
					if *transfertMode == "tcp" {
						token, errToken := client.GetToken()
						client, err = handlers.CreateClient(*transfertMode, addr)
						if err != nil {
							fmt.Println("Error reconnecting:", err)
							continue
						}
						if errToken == nil {
							client.SetToken(token)
							client.LoginWithToken(context.Background())
						}
					}
				}
			}

			err := handlers.Login(reader, client)
			if err != nil {
				fmt.Println("Error:", err)
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
					}
					if errToken == nil {
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
				continue
			}
			fmt.Println("LOGGED IN")

		case "register":
			err := handlers.Register(reader, client)
			if err != nil {
				fmt.Println("Error:", err)
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
						continue
					}
					if errToken == nil {
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
				continue
			}
			fmt.Println("Registration successful!")

		case "list":
			err := handlers.List(reader, client)
			if err != nil {
				fmt.Println("Error:", err)
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
						continue
					}

					if errToken == nil {
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
				continue
			}

		case "upload":
			err := handlers.Upload(reader, client)
			if err != nil {
				fmt.Println("Error:", err)
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
						continue
					}
					if errToken == nil {
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
			}

		case "download":
			err := handlers.Download(reader, client)
			if err != nil {
				fmt.Println("Error:", err)
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
						continue
					}
					if errToken == nil {
						fmt.Println("ici j'ajoute le token: ")
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
				continue
			}

		case "delete":
			err := handlers.Delete(reader, client)
			if err != nil {
				fmt.Println("Error:", err)
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
						continue
					}
					if errToken == nil {
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
				continue
			}

		case "health":
			msg, err := client.Healthy(context.Background())
			if err != nil {
				fmt.Println("Server not healthy")
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
						continue
					}
					if errToken == nil {
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
				continue
			}
			fmt.Println(msg)

		case "get token":
			token, err := client.GetToken()
			if err != nil {
				fmt.Println("No token, please log in")
				if *transfertMode == "tcp" {
					token, errToken := client.GetToken()
					client, err = handlers.CreateClient(*transfertMode, addr)
					if err != nil {
						fmt.Println("Error reconnecting:", err)
						continue
					}
					if errToken == nil {
						client.SetToken(token)
						client.LoginWithToken(context.Background())
					}
				}
				continue
			}
			fmt.Println("TOKEN = ", token)

		case "help":
			fmt.Println("Available commands:")
			fmt.Println("  login    - Login to the server")
			fmt.Println("  register - Create a new account")
			fmt.Println("  list     - List your files")
			fmt.Println("  upload   - Upload a file")
			fmt.Println("  download - Download a file")
			fmt.Println("  delete   - Delete a file")
			fmt.Println("  help     - Show this help message")
			fmt.Println("  exit     - Exit the application")

		default:
			fmt.Println("Unknown command:", cmd)
			fmt.Println("Type 'help' for available commands")
		}
	}
}
