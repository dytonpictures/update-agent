FROM node:24-alpine@sha256:deb5d6677935319519001805859a80efb24b45a7e9e291f574809f3b938eba6f
WORKDIR /app
COPY --chmod=0444 index.html stil.css import.js app.js server.mjs ./
USER node
EXPOSE 3000
CMD ["node","server.mjs"]
